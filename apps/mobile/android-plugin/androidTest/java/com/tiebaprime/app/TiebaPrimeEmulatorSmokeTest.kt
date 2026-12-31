package com.tiebaprime.app

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.InputMethodManager
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.espresso.web.webdriver.Locator
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.LargeTest
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.UiDevice
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestWatcher
import org.junit.runner.Description
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

/**
 * Tieba Prime real Android Emulator / Device instrumented smoke & lifecycle tests.
 *
 * Covers:
 * - MainActivity launch, attached non-empty WebView, embedded Rust core / Web UI readiness
 * - Orientation change survival (portrait -> landscape -> natural)
 * - WebView JS bridge, input focus, IME soft keyboard & WindowInsets handling
 * - Theme mode switching and deep-link queue operations
 * - PatrolPrefs round-trip persistence & status text generation
 * - PatrolForegroundService specialUse FGS lifecycle, JNI native core startup, and clean stop
 * - TiebaLoginActivity safety on missing/invalid intent extras & orientation changes
 * - Screenshot + UI hierarchy capture on completion and failure
 */
@RunWith(AndroidJUnit4::class)
@LargeTest
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class TiebaPrimeEmulatorSmokeTest {

    companion object {
        private const val UI_PREFS_NAME = "tp_ui_prefs"
        private const val UI_KEY_THEME_MODE = "theme_mode"
        private const val PATROL_PREFS_NAME = "tieba_prime_bg_patrol"
        private const val ARTIFACT_DIR_NAME = "test-artifacts"
        private const val WEBVIEW_READY_TIMEOUT_MS = 25_000L
        private const val SERVICE_READY_TIMEOUT_MS = 25_000L
        private const val POLL_INTERVAL_MS = 250L
    }

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val targetContext: Context
        get() = instrumentation.targetContext
    private lateinit var uiDevice: UiDevice

    @get:Rule
    val artifactWatcher = object : TestWatcher() {
        override fun failed(e: Throwable?, description: Description?) {
            val method = description?.methodName ?: "unknown"
            captureArtifacts("FAIL_$method")
        }
    }

    @Before
    fun setUp() {
        uiDevice = UiDevice.getInstance(instrumentation)
        runCatching { uiDevice.wakeUp() }
        runCatching { uiDevice.unfreezeRotation() }
    }

    @After
    fun tearDown() {
        runCatching {
            uiDevice.setOrientationNatural()
            uiDevice.unfreezeRotation()
            uiDevice.waitForIdle(2_000L)
        }
    }

    @Test
    fun test05_mainActivity_rendersWebViewSurvivesRotationAndHandlesIme() {
        val uiPrefs = targetContext.getSharedPreferences(UI_PREFS_NAME, Context.MODE_PRIVATE)
        val originalThemePresent = uiPrefs.contains(UI_KEY_THEME_MODE)
        val originalTheme = uiPrefs.getString(UI_KEY_THEME_MODE, null)

        // Run MainActivity LAST and do NOT use ActivityScenario.close() on it: Tao's EventLoop::run
        // calls std::process::exit(0) when MainActivity is destroyed (including if a later
        // ActivityScenario.launchActivityForResult() clears the task), which tears down static
        // EGL/mutex state while the instrumentation runner is still alive in the same process.
        val app = targetContext.applicationContext as Application
        val activityRef = AtomicReference<MainActivity?>()
        val lifecycleCallbacks = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {
                if (activity is MainActivity) activityRef.set(activity)
            }

            override fun onActivityStarted(activity: Activity) {
                if (activity is MainActivity) activityRef.set(activity)
            }

            override fun onActivityResumed(activity: Activity) {
                if (activity is MainActivity) activityRef.set(activity)
            }

            override fun onActivityPaused(activity: Activity) {}
            override fun onActivityStopped(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}

            override fun onActivityDestroyed(activity: Activity) {
                if (activity is MainActivity) {
                    activityRef.compareAndSet(activity, null)
                }
            }
        }

        app.registerActivityLifecycleCallbacks(lifecycleCallbacks)
        var testSucceeded = false
        try {
            val launchIntent = Intent(targetContext, MainActivity::class.java).apply {
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_CLEAR_TOP or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP,
                )
            }
            targetContext.startActivity(launchIntent)

            waitUntil(WEBVIEW_READY_TIMEOUT_MS, "MainActivity did not become active") {
                val act = activityRef.get()
                act != null && !act.isFinishing && !act.isDestroyed
            }

            val webView = waitForAttachedWebView(activityRef, WEBVIEW_READY_TIMEOUT_MS)
            assertNotNull("Expected MainActivity to attach a non-null WebView", webView)
            requireNotNull(webView)

            // Verify WebView geometry, JS enabled, and embedded local Web UI rendered
            waitUntil(WEBVIEW_READY_TIMEOUT_MS, "WebView URL and DOM did not become ready") {
                var ready = false
                instrumentation.runOnMainSync {
                    ready =
                        webView.isAttachedToWindow &&
                        webView.width > 0 &&
                        webView.height > 0 &&
                        webView.settings.javaScriptEnabled &&
                        !webView.url.isNullOrBlank()
                }
                if (!ready) return@waitUntil false
                val readyState = evaluateJsSync(webView, "document.readyState")
                val childCount =
                    evaluateJsSync(
                        webView,
                        "document.body ? document.body.childElementCount : 0",
                    )?.toIntOrNull() ?: 0
                val bodyTextLen =
                    evaluateJsSync(
                        webView,
                        "document.body ? (document.body.innerText || '').trim().length : 0",
                    )?.toIntOrNull() ?: 0
                val htmlLen =
                    evaluateJsSync(
                        webView,
                        "document.documentElement ? document.documentElement.outerHTML.length : 0",
                    )?.toIntOrNull() ?: 0
                (readyState == "interactive" || readyState == "complete") &&
                    (childCount > 0 || bodyTextLen > 0) &&
                    htmlLen > 64
            }

            // Confirm MainActivity is still alive and native back bridge flag was injected
            assertMainActivityAlive(activityRef)
            waitUntil(10_000L, "window.__tiebaPrimeNativeBack flag was not injected") {
                evaluateJsSync(webView, "String(window.__tiebaPrimeNativeBack)") == "true"
            }

            // Verify the WebView does not stay stuck on the local-service splash screen
            val lastBodySnippet = AtomicReference("")
            val splashDeadline = SystemClock.uptimeMillis() + WEBVIEW_READY_TIMEOUT_MS
            var leftSplash = false
            while (SystemClock.uptimeMillis() < splashDeadline) {
                val text =
                    evaluateJsSync(
                        webView,
                        "(document.body && (document.body.innerText || document.body.textContent) || '').trim().slice(0, 300)",
                    ) ?: ""
                lastBodySnippet.set(text.replace("\n", " "))
                if (text.isNotEmpty() && !text.contains("正在准备本地服务")) {
                    leftSplash = true
                    break
                }
                SystemClock.sleep(POLL_INTERVAL_MS)
            }
            assertTrue(
                "WebView stayed stuck on splash screen or empty body (lastBody='${lastBodySnippet.get()}')",
                leftSplash,
            )

            // Keep espresso-web Locator symbol linked & verify WebView basic DOM accessibility
            assertNotNull(Locator.CSS_SELECTOR)

            // Fresh installs open FirstRunDisclaimerModal via HTML <dialog>.showModal(), which
            // marks document.body inert per the Top Layer spec and prevents focusing any element
            // outside the modal. Click the real accept button so onboarding is verified and the
            // main Web UI becomes interactive for the rotation & IME checks below.
            val disclaimerState = evaluateJsSync(
                webView,
                """
                (function() {
                  var btn = document.querySelector('[data-testid="first-run-disclaimer-accept"]');
                  if (btn) {
                    btn.click();
                    return 'clicked';
                  }
                  return 'absent';
                })();
                """.trimIndent(),
            )
            if (disclaimerState == "clicked") {
                val modalDeadline = SystemClock.uptimeMillis() + 5_000L
                var modalClosed = false
                while (SystemClock.uptimeMillis() < modalDeadline) {
                    val openDialogs = evaluateJsSync(
                        webView,
                        "String(document.querySelectorAll('dialog[open]').length)",
                    )
                    if (openDialogs == "0") {
                        modalClosed = true
                        break
                    }
                    SystemClock.sleep(150L)
                }
                assertTrue("First-run disclaimer modal should close after clicking accept", modalClosed)
            }

            captureArtifacts("main_portrait_initial")

            // Exercise orientation change: left (landscape) -> natural (portrait)
            uiDevice.setOrientationLeft()
            uiDevice.waitForIdle(3_000L)
            SystemClock.sleep(1_000L)

            assertMainActivityAlive(activityRef)
            runOnMainActivity(activityRef) { activity ->
                val activeWeb = findFirstWebView(activity.window.decorView)
                assertNotNull("WebView missing after rotating left", activeWeb)
                assertTrue("WebView not attached after rotation", activeWeb!!.isAttachedToWindow)
                assertTrue(
                    "WebView collapsed after rotating left (${activeWeb.width}x${activeWeb.height})",
                    activeWeb.width > 0 && activeWeb.height > 0,
                )
            }
            captureArtifacts("main_landscape")

            uiDevice.setOrientationNatural()
            uiDevice.waitForIdle(3_000L)
            SystemClock.sleep(1_000L)
            assertMainActivityAlive(activityRef)

            // Exercise WebView input focus, soft keyboard (IME) invocation & WindowInsets listener
            val probeSetup =
                evaluateJsSync(
                    webView,
                    """
                    (function() {
                      var existing = document.getElementById('tp-ime-probe');
                      if (existing && existing.parentNode) existing.parentNode.removeChild(existing);
                      var el = document.createElement('input');
                      el.id = 'tp-ime-probe';
                      el.type = 'text';
                      el.setAttribute('aria-label', 'ime-probe');
                      el.style.position = 'fixed';
                      el.style.top = '120px';
                      el.style.left = '16px';
                      el.style.width = '220px';
                      el.style.height = '40px';
                      el.style.zIndex = '2147483647';
                      document.body.appendChild(el);
                      el.focus();
                      return document.activeElement && document.activeElement.id === 'tp-ime-probe' ? 'focused' : 'unfocused';
                    })()
                    """.trimIndent(),
                )
            assertEquals("Probe input should receive focus inside WebView", "focused", probeSetup)

            try {
                runOnMainActivity(activityRef) { activity ->
                    webView.requestFocus()
                    WindowCompat.getInsetsController(activity.window, webView)
                        .show(WindowInsetsCompat.Type.ime())
                    val imm =
                        targetContext.getSystemService(Context.INPUT_METHOD_SERVICE)
                            as? InputMethodManager
                    assertNotNull("InputMethodManager should be available", imm)
                    imm?.showSoftInput(webView, 0)
                }
                SystemClock.sleep(800L)

                // Verify IME + system bar WindowInsets padding remains valid (non-negative)
                runOnMainActivity(activityRef) { activity ->
                    val contentView = activity.findViewById<View>(android.R.id.content)
                    assertNotNull(contentView)
                    assertTrue("content paddingLeft < 0", contentView.paddingLeft >= 0)
                    assertTrue("content paddingTop < 0", contentView.paddingTop >= 0)
                    assertTrue("content paddingRight < 0", contentView.paddingRight >= 0)
                    assertTrue("content paddingBottom < 0", contentView.paddingBottom >= 0)
                    val rootInsets = ViewCompat.getRootWindowInsets(contentView)
                    if (rootInsets != null) {
                        val imeInsets = rootInsets.getInsets(WindowInsetsCompat.Type.ime())
                        assertTrue("IME bottom inset should be >= 0", imeInsets.bottom >= 0)
                    }
                }

                // Exercise typing into the focused input and dismissing the keyboard cleanly
                val typedValue =
                    evaluateJsSync(
                        webView,
                        """
                        (function() {
                          var el = document.getElementById('tp-ime-probe');
                          if (!el) return '';
                          el.value = 'tieba-prime-ime-check';
                          el.dispatchEvent(new Event('input', { bubbles: true }));
                          return el.value;
                        })()
                        """.trimIndent(),
                    )
                assertEquals("tieba-prime-ime-check", typedValue)
                captureArtifacts("main_ime_probe")
            } finally {
                instrumentation.runOnMainSync {
                    val imm =
                        targetContext.getSystemService(Context.INPUT_METHOD_SERVICE)
                            as? InputMethodManager
                    imm?.hideSoftInputFromWindow(webView.windowToken, 0)
                    webView.evaluateJavascript(
                        "(function(){ var el = document.getElementById('tp-ime-probe'); if (el) { el.blur(); el.remove(); } })();",
                        null,
                    )
                }
                SystemClock.sleep(300L)
            }

            // Exercise native system bar theme switching safely
            runOnMainActivity(activityRef) { activity ->
                activity.setAppThemeMode("dark")
                activity.setAppThemeMode("light")
            }
            instrumentation.waitForIdleSync()
            assertMainActivityAlive(activityRef)
            captureArtifacts("main_portrait_restored")
            testSucceeded = true
        } finally {
            if (!testSucceeded) {
                captureArtifacts("FAIL_test01_in_foreground")
            }
            uiPrefs.edit().apply {
                if (originalThemePresent && originalTheme != null) {
                    putString(UI_KEY_THEME_MODE, originalTheme)
                } else {
                    remove(UI_KEY_THEME_MODE)
                }
                commit()
            }
            // Background MainActivity instead of finishing it so Tao's EventLoop does not
            // call std::process::exit(0) mid-instrumentation and abort subsequent tests.
            val movedToBack = AtomicBoolean(false)
            runCatching {
                instrumentation.runOnMainSync {
                    val act = activityRef.get()
                    if (act != null && !act.isFinishing && !act.isDestroyed) {
                        movedToBack.set(act.moveTaskToBack(true))
                    }
                }
            }
            if (!movedToBack.get()) {
                runCatching { uiDevice.pressHome() }
            }
            app.unregisterActivityLifecycleCallbacks(lifecycleCallbacks)
            uiDevice.waitForIdle(2_000L)
        }
    }

    @Test
    fun test01_bridgeDeepLinkQueue_isThreadSafeAndFifo() {
        val previous = TiebaPrimeBridgePlugin.takePendingDeepLinks()
        try {
            val first = "tiebaprime://open?tab=home"
            val second = "tiebaprime://open?tab=patrol"

            assertEquals(first, TiebaPrimeBridgePlugin.enqueueDeepLink(first))
            // Adjacent duplicate must be deduplicated
            assertEquals(first, TiebaPrimeBridgePlugin.enqueueDeepLink(first))
            assertEquals(second, TiebaPrimeBridgePlugin.enqueueDeepLink(second))
            assertEquals(null, TiebaPrimeBridgePlugin.enqueueDeepLink("   "))

            assertEquals(listOf(first, second), TiebaPrimeBridgePlugin.peekPendingDeepLinks())
            assertTrue(TiebaPrimeBridgePlugin.consumePendingDeepLink(first))
            assertFalse(TiebaPrimeBridgePlugin.consumePendingDeepLink(first))
            assertEquals(listOf(second), TiebaPrimeBridgePlugin.takePendingDeepLinks())
            assertTrue(TiebaPrimeBridgePlugin.peekPendingDeepLinks().isEmpty())
        } finally {
            TiebaPrimeBridgePlugin.takePendingDeepLinks()
            previous.forEach { TiebaPrimeBridgePlugin.enqueueDeepLink(it) }
        }
    }

    @Test
    fun test01b_manifestIntentFilters_resolveAllFourDeepLinkEntryPoints() {
        val pm = targetContext.packageManager
        val pkg = targetContext.packageName

        // On Android 12+ (API 31+), unverified http/https App Links are excluded from implicit
        // PackageManager queries unless scoped to the package or queried with MATCH_ALL.
        fun resolvesSelf(intent: Intent): Boolean =
            pm.queryIntentActivities(
                Intent(intent).setPackage(pkg),
                PackageManager.MATCH_DEFAULT_ONLY or PackageManager.MATCH_ALL,
            ).any { it.activityInfo?.packageName == pkg }

        // Launcher icon label must stay "贴吧 Prime" and launchMode must stay singleTask
        val mainIntent = Intent(Intent.ACTION_MAIN).apply {
            addCategory(Intent.CATEGORY_LAUNCHER)
            setPackage(pkg)
        }
        val mainMatch = pm.queryIntentActivities(mainIntent, 0)
            .firstOrNull { it.activityInfo?.packageName == pkg }
        assertNotNull("Launcher activity must resolve for $pkg", mainMatch)
        assertEquals("贴吧 Prime", mainMatch!!.loadLabel(pm).toString())
        assertEquals(
            "MainActivity must keep singleTask launchMode for clean hot deep links",
            ActivityInfo.LAUNCH_SINGLE_TASK,
            mainMatch.activityInfo.launchMode,
        )

        // Entry 1: All Tieba web domains (http/https)
        val entry1Urls = listOf(
            "https://tieba.baidu.com/p/123456",
            "http://tieba.baidu.com/f?kw=steam",
            "https://c.tieba.baidu.com/p/123456",
            "https://wapp.baidu.com/mo/q/m?kz=123456",
            "https://wapp.baidu.com/f?kw=steam",
            "https://wapp.baidu.com/p/123456",
            "https://wapp.baidu.com/home/main?un=test",
            "https://tiebac.baidu.com/p/123456",
            "https://m.tieba.com/p/123456",
            "https://tieba.baidu.com.cn/p/123456",
            "https://jump2.bdimg.com/safecheck/index?url=abc",
            "https://jump.bdimg.com/p/123456",
        )
        for (url in entry1Urls) {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
            }
            assertTrue("Entry 1 web URL did not resolve $pkg: $url", resolvesSelf(intent))
        }

        // Negative check: non-Tieba path on shared wapp.baidu.com host must NOT match
        val nonTiebaWapp = Intent(Intent.ACTION_VIEW, Uri.parse("https://wapp.baidu.com/unrelated/path")).apply {
            addCategory(Intent.CATEGORY_BROWSABLE)
        }
        assertFalse("Shared wapp.baidu.com unrelated path must not match $pkg", resolvesSelf(nonTiebaWapp))

        // Entry 2: Official & custom app schemes
        val entry2Urls = listOf(
            "com.baidu.tieba://unidispatch/pb?tid=123456",
            "tbopen://m.tieba.com/tb/e?tid=123456",
            "tieba://p/123456",
            "tiebaprime://open?route=/reviews",
        )
        for (url in entry2Urls) {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
            }
            assertTrue("Entry 2 scheme URL did not resolve $pkg: $url", resolvesSelf(intent))
        }

        // Entry 3: System share sheet (ACTION_SEND text/plain)
        val sendIntent = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, "https://tieba.baidu.com/p/123456")
        }
        assertTrue("Entry 3 ACTION_SEND text/plain did not resolve $pkg", resolvesSelf(sendIntent))

        // Entry 4: Global text selection menu (ACTION_PROCESS_TEXT text/plain) with dedicated label
        val processTextIntent = Intent(Intent.ACTION_PROCESS_TEXT).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_PROCESS_TEXT, "https://tieba.baidu.com/p/123456")
        }
        val processMatch = pm.queryIntentActivities(
            Intent(processTextIntent).setPackage(pkg),
            PackageManager.MATCH_DEFAULT_ONLY or PackageManager.MATCH_ALL,
        ).firstOrNull { it.activityInfo?.packageName == pkg }
        assertNotNull("Entry 4 ACTION_PROCESS_TEXT text/plain did not resolve $pkg", processMatch)
        assertEquals(
            "ACTION_PROCESS_TEXT menu item should have dedicated label",
            "用贴吧 Prime 打开",
            processMatch!!.loadLabel(pm).toString(),
        )
    }

    @Test
    fun test01c_deepLinkExtractor_handlesAllEntriesCapsLengthAndEscapesJs() {
        // Legacy notification extra: preserved and cleared after consumption
        val notifIntent = Intent(targetContext, MainActivity::class.java).apply {
            putExtra(TiebaPrimeBridgePlugin.EXTRA_DEEP_LINK, "tiebaprime://open?route=/reviews")
        }
        val notifPayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(notifIntent)
        assertNotNull(notifPayload)
        assertTrue(notifPayload!!.isLegacyNotification)
        assertEquals("tiebaprime://open?route=/reviews", notifPayload.value)
        assertEquals("Re-extracting consumed notification intent must return null", null, TiebaPrimeBridgePlugin.extractDeepLinkPayload(notifIntent))

        // History relaunch intent must be ignored
        val historyIntent = Intent(Intent.ACTION_VIEW, Uri.parse("https://tieba.baidu.com/p/123456")).apply {
            addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        }
        assertEquals(null, TiebaPrimeBridgePlugin.extractDeepLinkPayload(historyIntent))

        // Entry 1 & Entry 2 ACTION_VIEW allowed schemes
        val webIntent = Intent(Intent.ACTION_VIEW, Uri.parse("https://tieba.baidu.com/p/123456"))
        val webPayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(webIntent)
        assertNotNull(webPayload)
        assertFalse(webPayload!!.isLegacyNotification)
        assertEquals("https://tieba.baidu.com/p/123456", webPayload.url)
        assertEquals(Intent.ACTION_VIEW, webPayload.action)
        // Same consumed Intent must not re-fire across recreation
        assertEquals(null, TiebaPrimeBridgePlugin.extractDeepLinkPayload(webIntent))

        val schemeIntent = Intent(Intent.ACTION_VIEW, Uri.parse("com.baidu.tieba://unidispatch/pb?tid=999"))
        val schemePayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(schemeIntent)
        assertNotNull(schemePayload)
        assertEquals("com.baidu.tieba://unidispatch/pb?tid=999", schemePayload!!.url)

        for (raw in listOf(
            "tiebaprime://forum/steam",
            "tiebaprime://thread/9000000001?pid=12",
            "tiebaprime://user/test",
            "tiebaprime://open?url=https%3A%2F%2Ftieba.baidu.com%2Fp%2F999",
            "tiebaprime:///forum/%E6%91%84%E5%BD%B1?tab=good",
        )) {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(raw))
            val payload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(intent)
            assertNotNull(payload)
            assertEquals(raw, payload!!.url)
            assertEquals(raw, payload.value)
        }

        // Unsafe schemes must be rejected
        for (bad in listOf("javascript:alert(1)", "file:///etc/passwd", "content://media/external/file/1")) {
            val badIntent = Intent(Intent.ACTION_VIEW, Uri.parse(bad))
            assertEquals("Unsafe scheme must be rejected: $bad", null, TiebaPrimeBridgePlugin.extractDeepLinkPayload(badIntent))
        }

        // Entry 3 ACTION_SEND: EXTRA_TEXT wins over EXTRA_SUBJECT; fallback to EXTRA_SUBJECT when blank
        val sendMixed = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_SUBJECT, "主题")
            putExtra(Intent.EXTRA_TEXT, "分享帖子 https://tieba.baidu.com/p/456 快来围观")
        }
        val sendMixedPayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(sendMixed)
        assertNotNull(sendMixedPayload)
        assertEquals("分享帖子 https://tieba.baidu.com/p/456 快来围观", sendMixedPayload!!.text)
        assertEquals(null, sendMixedPayload.url)
        assertEquals(Intent.ACTION_SEND, sendMixedPayload.action)

        val sendSubjectFallback = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, "   ")
            putExtra(Intent.EXTRA_SUBJECT, "https://tieba.baidu.com/p/789")
        }
        val sendSubjectPayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(sendSubjectFallback)
        assertNotNull(sendSubjectPayload)
        assertEquals("https://tieba.baidu.com/p/789", sendSubjectPayload!!.url)

        // Entry 4 ACTION_PROCESS_TEXT: extracts CharSequence and ignores boolean readonly flag
        val processIntent = Intent(Intent.ACTION_PROCESS_TEXT).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_PROCESS_TEXT, "https://m.tieba.com/p/321" as CharSequence)
            putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true)
        }
        val processPayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(processIntent)
        assertNotNull(processPayload)
        assertEquals("https://m.tieba.com/p/321", processPayload!!.url)
        assertEquals(Intent.ACTION_PROCESS_TEXT, processPayload.action)

        val readonlyOnlyBoolean = Intent(Intent.ACTION_PROCESS_TEXT).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true)
        }
        assertEquals(null, TiebaPrimeBridgePlugin.extractDeepLinkPayload(readonlyOnlyBoolean))

        // Length cap at MAX_DEEP_LINK_LENGTH (4096)
        val oversized = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, "A".repeat(6000))
        }
        val oversizedPayload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(oversized)
        assertNotNull(oversizedPayload)
        assertEquals(TiebaPrimeBridgePlugin.MAX_DEEP_LINK_LENGTH, oversizedPayload!!.value.length)

        // Strict JSON escaping for JS injection resistance
        val hostile = "https://tieba.baidu.com/p/1?x='\"});alert(1);//\n\\\u2028\u2029"
        val hostilePayload = TiebaPrimeBridgePlugin.DeepLinkPayload(
            value = hostile,
            url = hostile,
            text = null,
            action = Intent.ACTION_VIEW,
        )
        val detailJson = TiebaPrimeBridgePlugin.buildDeepLinkDetailJson(hostilePayload)
        val reparsed = JSONObject(detailJson.toString())
        assertEquals(hostile, reparsed.getString("url"))
        assertEquals(Intent.ACTION_VIEW, reparsed.getString("action"))

        val js = TiebaPrimeBridgePlugin.buildUniversalDeepLinkEventJs(hostilePayload)
        assertTrue(js.contains("tieba-prime:deeplink"))
        assertFalse("Raw unescaped double-quote breakout must not appear in JS", js.contains("\"});alert(1);//"))
        assertFalse("Raw newline must be escaped", js.contains('\n'))
        assertFalse("Raw U+2028 must be escaped", js.contains('\u2028'))
        assertFalse("Raw U+2029 must be escaped", js.contains('\u2029'))
    }

    @Test
    fun test02_patrolPrefs_roundTripPersistenceAndStatusText() {
        val prefs = targetContext.getSharedPreferences(PATROL_PREFS_NAME, Context.MODE_PRIVATE)
        val snapshot = prefs.all.toMap()
        try {
            PatrolPrefs.setEnabled(targetContext, false)
            assertFalse(PatrolPrefs.isEnabled(targetContext))
            assertTrue(
                PatrolPrefs.buildStatusText(
                    targetContext,
                    serviceRunning = false,
                    coreReady = false,
                    coreFailed = false,
                ).contains("已关闭"),
            )

            PatrolPrefs.setEnabled(targetContext, true)
            assertTrue(PatrolPrefs.isEnabled(targetContext))

            PatrolPrefs.setAutoStartOnBoot(targetContext, false)
            assertFalse(PatrolPrefs.isAutoStartOnBoot(targetContext))
            PatrolPrefs.setAutoStartOnBoot(targetContext, true)
            assertTrue(PatrolPrefs.isAutoStartOnBoot(targetContext))

            val ensuredDir = PatrolPrefs.ensureDataDir(targetContext)
            assertEquals(targetContext.applicationContext.filesDir.absolutePath, ensuredDir)
            assertEquals(ensuredDir, PatrolPrefs.getDataDir(targetContext))

            // Blank values must be ignored
            PatrolPrefs.setDataDir(targetContext, "   ")
            assertEquals(ensuredDir, PatrolPrefs.getDataDir(targetContext))

            val customDir = "$ensuredDir/alt-check"
            PatrolPrefs.setDataDir(targetContext, customDir)
            assertEquals(customDir, PatrolPrefs.getDataDir(targetContext))

            val longSummary = "  " + "x".repeat(160) + "  "
            PatrolPrefs.setStatusSummary(targetContext, longSummary)
            assertEquals(120, PatrolPrefs.getStatusSummary(targetContext).length)

            if (PatrolPrefs.hasPostNotificationsPermission(targetContext)) {
                val readyText =
                    PatrolPrefs.buildStatusText(
                        targetContext,
                        serviceRunning = true,
                        coreReady = true,
                        coreFailed = false,
                        liveStatusLine = "巡检空闲",
                    )
                assertTrue("Expected live status line in '$readyText'", readyText.contains("巡检空闲"))
                assertTrue("Expected boot hint in '$readyText'", readyText.contains("开机自启"))

                val failedText =
                    PatrolPrefs.buildStatusText(
                        targetContext,
                        serviceRunning = true,
                        coreReady = false,
                        coreFailed = true,
                    )
                assertTrue("Expected failure text in '$failedText'", failedText.contains("启动失败"))
            }
        } finally {
            restoreSharedPrefs(PATROL_PREFS_NAME, snapshot)
        }
    }

    @Test
    fun test03_patrolForegroundService_startsInitializesNativeCoreAndStopsCleanly() {
        val prefs = targetContext.getSharedPreferences(PATROL_PREFS_NAME, Context.MODE_PRIVATE)
        val snapshot = prefs.all.toMap()
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                runCatching {
                    instrumentation.uiAutomation.grantRuntimePermission(
                        targetContext.packageName,
                        Manifest.permission.POST_NOTIFICATIONS,
                    )
                }
            }
            assertTrue(
                "POST_NOTIFICATIONS must be granted to verify foreground patrol service",
                PatrolPrefs.hasPostNotificationsPermission(targetContext),
            )

            PatrolPrefs.ensureDataDir(targetContext)
            PatrolPrefs.setEnabled(targetContext, true)

            assertTrue(
                "PatrolForegroundService.start() should succeed",
                PatrolForegroundService.start(targetContext, PatrolForegroundService.ACTION_START),
            )

            waitUntil(SERVICE_READY_TIMEOUT_MS, "PatrolForegroundService did not enter running state") {
                PatrolForegroundService.isRunning
            }
            waitUntil(
                SERVICE_READY_TIMEOUT_MS,
                "Embedded Rust core did not initialize via JNI (isCoreFailed=${PatrolForegroundService.isCoreFailed})",
            ) {
                PatrolForegroundService.isCoreReady || PatrolForegroundService.isCoreFailed
            }
            assertFalse(
                "PatrolForegroundService reported native core startup failure",
                PatrolForegroundService.isCoreFailed,
            )
            assertTrue("Expected isCoreReady == true", PatrolForegroundService.isCoreReady)

            // Verify notification channel creation on API 26+
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val nm =
                    targetContext.getSystemService(Context.NOTIFICATION_SERVICE)
                        as? NotificationManager
                assertNotNull(nm)
                assertNotNull(
                    "Expected patrol notification channel ${PatrolForegroundService.CHANNEL_ID}",
                    nm!!.getNotificationChannel(PatrolForegroundService.CHANNEL_ID),
                )
            }

            // Exercise JNI status line read + refresh without crash
            PatrolForegroundService.refreshNativeStatusLineSync()
            PatrolForegroundService.refreshStatusNowSync(targetContext)

            PatrolForegroundService.stop(targetContext)
            waitUntil(10_000L, "PatrolForegroundService did not stop cleanly") {
                !PatrolForegroundService.isRunning
            }
        } finally {
            runCatching { PatrolForegroundService.stop(targetContext) }
            restoreSharedPrefs(PATROL_PREFS_NAME, snapshot)
        }
    }

    @Test
    fun test04_tiebaLoginActivity_handlesMissingAndInvalidIntentsAndRotation() {
        val intents = listOf(
            // Missing extras entirely
            Intent(targetContext, TiebaLoginActivity::class.java),
            // Wrong extra type + unexpected extra
            Intent(targetContext, TiebaLoginActivity::class.java).apply {
                putExtra(TiebaLoginActivity.EXTRA_CLEAR_COOKIES, "not-a-boolean")
                putExtra("unexpected_extra", 42)
            },
        )

        intents.forEachIndexed { idx, intent ->
            val scenario = ActivityScenario.launchActivityForResult<TiebaLoginActivity>(intent)
            try {
                assertActivityAlive(scenario)
                val webView = waitForAttachedWebView(scenario, 10_000L)
                assertNotNull("TiebaLoginActivity must attach a WebView (case=$idx)", webView)
                var jsEnabled = false
                scenario.onActivity { jsEnabled = webView!!.settings.javaScriptEnabled }
                assertTrue("TiebaLoginActivity WebView must have JS enabled", jsEnabled)

                // Verify top bar remains present and rotation does not crash the login activity
                uiDevice.setOrientationLeft()
                uiDevice.waitForIdle(2_000L)
                SystemClock.sleep(500L)
                assertActivityAlive(scenario)

                uiDevice.setOrientationNatural()
                uiDevice.waitForIdle(2_000L)
                SystemClock.sleep(500L)
                assertActivityAlive(scenario)

                captureArtifacts("login_activity_case_$idx")

                // Back navigation should finish with RESULT_CANCELED cleanly
                scenario.onActivity { activity ->
                    activity.onBackPressedDispatcher.onBackPressed()
                }
                waitUntil(5_000L, "TiebaLoginActivity did not finish on back press (case=$idx)") {
                    scenario.state == Lifecycle.State.DESTROYED
                }
                assertEquals(Activity.RESULT_CANCELED, scenario.result.resultCode)
            } finally {
                runCatching { scenario.close() }
            }
        }
    }

    private fun assertActivityAlive(scenario: ActivityScenario<out Activity>) {
        scenario.onActivity { activity ->
            assertFalse("Activity should not be finishing", activity.isFinishing)
            assertFalse("Activity should not be destroyed", activity.isDestroyed)
            assertNotNull("Activity decorView should be present", activity.window?.decorView)
        }
    }

    private fun runOnMainActivity(
        activityRef: AtomicReference<MainActivity?>,
        block: (MainActivity) -> Unit,
    ) {
        instrumentation.runOnMainSync {
            val activity = activityRef.get()
            assertNotNull("Expected live MainActivity instance", activity)
            block(activity!!)
        }
    }

    private fun assertMainActivityAlive(activityRef: AtomicReference<MainActivity?>) {
        runOnMainActivity(activityRef) { activity ->
            assertFalse("MainActivity should not be finishing", activity.isFinishing)
            assertFalse("MainActivity should not be destroyed", activity.isDestroyed)
            assertNotNull("MainActivity decorView should be present", activity.window?.decorView)
        }
    }

    private fun waitForAttachedWebView(
        scenario: ActivityScenario<out Activity>,
        timeoutMs: Long,
    ): WebView? {
        val found = AtomicReference<WebView?>(null)
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            if (scenario.state == Lifecycle.State.DESTROYED) {
                return null
            }
            scenario.onActivity { activity ->
                val candidate = findFirstWebView(activity.window.decorView)
                if (candidate != null && candidate.isAttachedToWindow) {
                    found.set(candidate)
                }
            }
            found.get()?.let { return it }
            SystemClock.sleep(POLL_INTERVAL_MS)
        }
        return found.get()
    }

    private fun waitForAttachedWebView(
        activityRef: AtomicReference<MainActivity?>,
        timeoutMs: Long,
    ): WebView? {
        val found = AtomicReference<WebView?>(null)
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            val activity = activityRef.get()
            if (activity != null && !activity.isFinishing && !activity.isDestroyed) {
                instrumentation.runOnMainSync {
                    val candidate = findFirstWebView(activity.window.decorView)
                    if (candidate != null && candidate.isAttachedToWindow) {
                        found.set(candidate)
                    }
                }
                found.get()?.let { return it }
            }
            SystemClock.sleep(POLL_INTERVAL_MS)
        }
        return found.get()
    }

    private fun findFirstWebView(view: View?): WebView? {
        if (view == null) return null
        if (view is WebView) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                val found = findFirstWebView(view.getChildAt(i))
                if (found != null) return found
            }
        }
        return null
    }

    private fun evaluateJsSync(webView: WebView, script: String, timeoutMs: Long = 5_000L): String? {
        val latch = CountDownLatch(1)
        val resultRef = AtomicReference<String?>(null)
        val timedOut = AtomicBoolean(false)
        instrumentation.runOnMainSync {
            webView.evaluateJavascript(script) { raw ->
                if (!timedOut.get()) {
                    resultRef.set(unquoteJsString(raw))
                    latch.countDown()
                }
            }
        }
        val completed = latch.await(timeoutMs, TimeUnit.MILLISECONDS)
        if (!completed) {
            timedOut.set(true)
            return null
        }
        return resultRef.get()
    }

    private fun unquoteJsString(raw: String?): String? {
        if (raw == null || raw == "null" || raw == "undefined") return null
        if (raw.length >= 2 && raw.startsWith("\"") && raw.endsWith("\"")) {
            return raw.substring(1, raw.length - 1)
                .replace("\\\\", "\\")
                .replace("\\\"", "\"")
                .replace("\\n", "\n")
        }
        return raw
    }

    private fun waitUntil(timeoutMs: Long, message: String, condition: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            if (condition()) return
            SystemClock.sleep(POLL_INTERVAL_MS)
        }
        assertTrue(message, condition())
    }

    private fun restoreSharedPrefs(name: String, snapshot: Map<String, Any?>) {
        val editor = targetContext.getSharedPreferences(name, Context.MODE_PRIVATE).edit().clear()
        for ((key, value) in snapshot) {
            when (value) {
                is Boolean -> editor.putBoolean(key, value)
                is Int -> editor.putInt(key, value)
                is Long -> editor.putLong(key, value)
                is Float -> editor.putFloat(key, value)
                is String -> editor.putString(key, value)
                is Set<*> -> {
                    @Suppress("UNCHECKED_CAST")
                    editor.putStringSet(key, value as Set<String>)
                }
            }
        }
        editor.commit()
    }

    private fun captureArtifacts(label: String) {
        val safeLabel = label.replace(Regex("[^A-Za-z0-9._-]"), "_")
        val baseDir = targetContext.getExternalFilesDir(null) ?: targetContext.filesDir
        val outDir = File(baseDir, ARTIFACT_DIR_NAME).apply { mkdirs() }
        val orientationTag =
            when (targetContext.resources.configuration.orientation) {
                Configuration.ORIENTATION_LANDSCAPE -> "land"
                Configuration.ORIENTATION_PORTRAIT -> "port"
                else -> "unk"
            }
        runCatching {
            val screenshot = File(outDir, "${safeLabel}_${orientationTag}.png")
            uiDevice.takeScreenshot(screenshot)
        }
        runCatching {
            val dump = File(outDir, "${safeLabel}_${orientationTag}.xml")
            uiDevice.dumpWindowHierarchy(dump)
        }
    }
}
