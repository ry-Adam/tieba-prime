package com.tiebaprime.app

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Color
import android.net.http.SslError
import android.os.Build
import android.os.Bundle
import android.os.Message
import android.os.SystemClock
import android.view.KeyEvent
import android.view.View
import android.webkit.ClientCertRequest
import android.webkit.HttpAuthHandler
import android.webkit.RenderProcessGoneDetail
import android.webkit.SafeBrowsingResponse
import android.webkit.SslErrorHandler
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.lang.ref.WeakReference
import java.util.Collections
import java.util.WeakHashMap

class MainActivity : TauriActivity() {
  companion object {
    private const val PREFS_NAME = "tp_ui_prefs"
    private const val KEY_THEME_MODE = "theme_mode"
    private const val BACK_EXIT_WINDOW_MS = 2000L
    private const val INJECT_NATIVE_BACK_FLAG_JS =
      "(function(){ window.__tiebaPrimeNativeBack = true; })();"
    private const val HANDLE_BACK_JS =
      "(function(){ window.__tiebaPrimeNativeBack = true; return typeof window.__tiebaPrimeHandleBack === 'function' ? Boolean(window.__tiebaPrimeHandleBack()) : false; })()"
  }

  private var appThemeMode: String = "system"
  private var activeWebView: WeakReference<WebView>? = null
  private val documentStartScriptInstalled = Collections.newSetFromMap(WeakHashMap<WebView, Boolean>())
  private var lastRootBackPressedAt: Long = 0L

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    activeWebView = WeakReference(webView)
    webView.settings.setSupportZoom(false)
    webView.settings.builtInZoomControls = false
    webView.settings.displayZoomControls = false
    installNativeBackHook(webView)
    markNativeBackActive(webView)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    // 提前固化与 Tauri app_data_dir() 对齐的数据目录，确保无界面拉活打开同一个 SQLite 文件
    PatrolPrefs.ensureDataDir(this)
    if (PatrolPrefs.isEnabled(this) && PatrolPrefs.hasPostNotificationsPermission(this)) {
      PatrolWatchdogJobService.schedule(this)
      PatrolReviveReceiver.scheduleHeartbeat(this)
      PatrolForegroundService.start(this, PatrolForegroundService.ACTION_START)
      PatrolTileService.requestRefresh(this)
    }

    appThemeMode =
      getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .getString(KEY_THEME_MODE, "system")
        ?: "system"

    // 冷启动消费通知深链（EXTRA_DEEP_LINK）与 tiebaprime://open 入口；配置变更/进程重建时不重复消费
    if (savedInstanceState == null) {
      consumeDeepLinkFromIntent(intent, isColdStart = true)
    }

    val contentView = findViewById<View>(android.R.id.content)
    applySystemBarsTheme()

    // 方案 A：原生直接为根内容容器应用系统栏、挖孔屏与软键盘内边距，
    // 严禁同时向 WebView 注入 --tp-safe-* CSS 变量，避免双倍留白。
    ViewCompat.setOnApplyWindowInsetsListener(contentView) { view, windowInsets ->
      val insets = windowInsets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime(),
      )
      view.setPadding(insets.left, insets.top, insets.right, insets.bottom)
      WindowInsetsCompat.CONSUMED
    }
    ViewCompat.requestApplyInsets(contentView)

    // 接管系统返回键与全面屏侧滑返回手势，交由前端确定性返回栈优先处理
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          val webView = activeWebView?.get()
          if (webView == null) {
            handleRootBackExit()
            return
          }
          webView.evaluateJavascript(HANDLE_BACK_JS) { result ->
            if (result != "true") {
              runOnUiThread { handleRootBackExit() }
            }
          }
        }
      },
    )
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    consumeDeepLinkFromIntent(intent, isColdStart = false)
  }

  override fun onPause() {
    activeWebView?.get()?.let { webView ->
      runCatching { webView.onPause() }
    }
    super.onPause()
  }

  override fun onResume() {
    super.onResume()
    applySystemBarsTheme()
    activeWebView?.get()?.let {
      installNativeBackHook(it)
      markNativeBackActive(it)
      forceWebViewRepaint(it)
    }
  }

  /**
   * 从后台回到前台时，部分 Android WebView 版本在 onPause/onResume 后会停留在白屏/旧帧，
   * 直到用户触摸屏幕才重新绘制。恢复时主动恢复定时器、请求重排并触发一次重绘，同时向前端派发
   * resize 事件让视图重新同步。
   */
  @Suppress("DEPRECATION")
  private fun forceWebViewRepaint(webView: WebView) {
    webView.post {
      if (!webView.isAttachedToWindow) return@post
      runCatching { webView.onResume() }
      runCatching { webView.resumeTimers() }
      runCatching {
        webView.evaluateJavascript(
          "(function(){try{window.dispatchEvent(new Event('resize'));}catch(e){}})();",
          null,
        )
      }
      webView.requestLayout()
      webView.invalidate()
    }
  }

  /**
   * 统一提取通知 PendingIntent（[TiebaPrimeBridgePlugin.EXTRA_DEEP_LINK]）与 4 入口深链/分享/划词：
   * - 先写入插件 companion 层的线程安全待消费队列，避免冷启动或监听方未就绪时丢失；
   * - 热启动且监听方已就绪时通过 JSONObject 安全序列化的 CustomEvent 派发，仅确认消费后移除对应队列项。
   */
  private fun consumeDeepLinkFromIntent(intent: Intent?, isColdStart: Boolean) {
    val payload = TiebaPrimeBridgePlugin.extractDeepLinkPayload(intent, markConsumed = true) ?: return
    val queued = TiebaPrimeBridgePlugin.enqueueDeepLink(payload.value) ?: return

    if (TiebaPrimeBridgePlugin.tryTriggerDeepLinkListener(queued)) {
      TiebaPrimeBridgePlugin.consumePendingDeepLink(queued)
      return
    }
    if (!isColdStart) {
      dispatchDeepLinkToWebView(payload.copy(value = queued))
    }
  }

  private fun dispatchDeepLinkToWebView(payload: TiebaPrimeBridgePlugin.DeepLinkPayload) {
    val webView = activeWebView?.get() ?: return
    val js = if (payload.isLegacyNotification) {
      TiebaPrimeBridgePlugin.buildLegacyDeepLinkEventJs(payload.value)
    } else {
      TiebaPrimeBridgePlugin.buildUniversalDeepLinkEventJs(payload)
    }
    webView.post {
      webView.evaluateJavascript(js) { result ->
        if (result == "true") {
          TiebaPrimeBridgePlugin.consumePendingDeepLink(payload.value)
        }
      }
    }
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    applySystemBarsTheme(newConfig)
  }

  private fun installNativeBackHook(webView: WebView) {
    if (
      WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT) &&
      documentStartScriptInstalled.add(webView)
    ) {
      runCatching {
        WebViewCompat.addDocumentStartJavaScript(
          webView,
          INJECT_NATIVE_BACK_FLAG_JS,
          setOf("*"),
        )
      }.onFailure {
        documentStartScriptInstalled.remove(webView)
      }
    }

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val currentClient = webView.webViewClient
      if (currentClient !is NativeBackInjectingWebViewClient) {
        webView.webViewClient = NativeBackInjectingWebViewClient(currentClient)
      }
    }
  }

  private fun markNativeBackActive(webView: WebView) {
    webView.post {
      webView.evaluateJavascript(INJECT_NATIVE_BACK_FLAG_JS, null)
    }
  }

  private inner class NativeBackInjectingWebViewClient(
    private val delegate: WebViewClient,
  ) : WebViewClient() {

    override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean =
      delegate.shouldOverrideUrlLoading(view, request)

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun shouldOverrideUrlLoading(view: WebView?, url: String?): Boolean =
      delegate.shouldOverrideUrlLoading(view, url)

    override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
      delegate.onPageStarted(view, url, favicon)
      view?.let { markNativeBackActive(it) }
    }

    override fun onPageCommitVisible(view: WebView?, url: String?) {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
        delegate.onPageCommitVisible(view, url)
      } else {
        super.onPageCommitVisible(view, url)
      }
      view?.let { markNativeBackActive(it) }
    }

    override fun onPageFinished(view: WebView?, url: String?) {
      delegate.onPageFinished(view, url)
      view?.let { markNativeBackActive(it) }
    }

    override fun onLoadResource(view: WebView?, url: String?) {
      delegate.onLoadResource(view, url)
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun shouldInterceptRequest(view: WebView?, url: String?): WebResourceResponse? =
      delegate.shouldInterceptRequest(view, url)

    override fun shouldInterceptRequest(
      view: WebView?,
      request: WebResourceRequest?,
    ): WebResourceResponse? = delegate.shouldInterceptRequest(view, request)

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onTooManyRedirects(view: WebView?, cancelMsg: Message?, continueMsg: Message?) {
      delegate.onTooManyRedirects(view, cancelMsg, continueMsg)
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onReceivedError(
      view: WebView?,
      errorCode: Int,
      description: String?,
      failingUrl: String?,
    ) {
      delegate.onReceivedError(view, errorCode, description, failingUrl)
    }

    override fun onReceivedError(
      view: WebView?,
      request: WebResourceRequest?,
      error: WebResourceError?,
    ) {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
        delegate.onReceivedError(view, request, error)
      } else {
        super.onReceivedError(view, request, error)
      }
    }

    override fun onReceivedHttpError(
      view: WebView?,
      request: WebResourceRequest?,
      errorResponse: WebResourceResponse?,
    ) {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
        delegate.onReceivedHttpError(view, request, errorResponse)
      } else {
        super.onReceivedHttpError(view, request, errorResponse)
      }
    }

    override fun onFormResubmission(view: WebView?, dontResend: Message?, resend: Message?) {
      delegate.onFormResubmission(view, dontResend, resend)
    }

    override fun doUpdateVisitedHistory(view: WebView?, url: String?, isReload: Boolean) {
      delegate.doUpdateVisitedHistory(view, url, isReload)
    }

    override fun onReceivedSslError(
      view: WebView?,
      handler: SslErrorHandler?,
      error: SslError?,
    ) {
      delegate.onReceivedSslError(view, handler, error)
    }

    override fun onReceivedClientCertRequest(view: WebView?, request: ClientCertRequest?) {
      delegate.onReceivedClientCertRequest(view, request)
    }

    override fun onReceivedHttpAuthRequest(
      view: WebView?,
      handler: HttpAuthHandler?,
      host: String?,
      realm: String?,
    ) {
      delegate.onReceivedHttpAuthRequest(view, handler, host, realm)
    }

    override fun shouldOverrideKeyEvent(view: WebView?, event: KeyEvent?): Boolean =
      delegate.shouldOverrideKeyEvent(view, event)

    override fun onUnhandledKeyEvent(view: WebView?, event: KeyEvent?) {
      delegate.onUnhandledKeyEvent(view, event)
    }

    override fun onScaleChanged(view: WebView?, oldScale: Float, newScale: Float) {
      delegate.onScaleChanged(view, oldScale, newScale)
    }

    override fun onReceivedLoginRequest(
      view: WebView?,
      realm: String?,
      account: String?,
      args: String?,
    ) {
      delegate.onReceivedLoginRequest(view, realm, account, args)
    }

    override fun onRenderProcessGone(
      view: WebView?,
      detail: RenderProcessGoneDetail?,
    ): Boolean =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        delegate.onRenderProcessGone(view, detail)
      } else {
        super.onRenderProcessGone(view, detail)
      }

    override fun onSafeBrowsingHit(
      view: WebView?,
      request: WebResourceRequest?,
      threatType: Int,
      callback: SafeBrowsingResponse?,
    ) {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
        delegate.onSafeBrowsingHit(view, request, threatType, callback)
      } else {
        super.onSafeBrowsingHit(view, request, threatType, callback)
      }
    }
  }

  private fun handleRootBackExit() {
    val now = SystemClock.elapsedRealtime()
    if (now - lastRootBackPressedAt <= BACK_EXIT_WINDOW_MS) {
      lastRootBackPressedAt = 0L
      moveTaskToBack(true)
    } else {
      lastRootBackPressedAt = now
      Toast.makeText(this, "再按一次退出贴吧 Prime", Toast.LENGTH_SHORT).show()
    }
  }

  fun setAppThemeMode(mode: String) {
    val normalized =
      when (mode.trim().lowercase()) {
        "dark" -> "dark"
        "light" -> "light"
        else -> "system"
      }
    appThemeMode = normalized
    getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
      .edit()
      .putString(KEY_THEME_MODE, normalized)
      .apply()
    runOnUiThread { applySystemBarsTheme(resources.configuration) }
  }

  @Suppress("DEPRECATION")
  private fun applySystemBarsTheme(config: Configuration = resources.configuration) {
    val contentView = findViewById<View>(android.R.id.content) ?: return
    val isNightMode =
      when (appThemeMode) {
        "dark" -> true
        "light" -> false
        else ->
          (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES
      }
    // 与 WebView 顶栏/底栏 bg-panel（夜间 #161A20 / 日间 #FFFFFF）严格对齐，消除上下白边与色差
    val bgColor = Color.parseColor(if (isNightMode) "#161A20" else "#FFFFFF")

    contentView.setBackgroundColor(bgColor)
    window.decorView.setBackgroundColor(bgColor)
    window.statusBarColor = Color.TRANSPARENT
    window.navigationBarColor = Color.TRANSPARENT
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      window.isStatusBarContrastEnforced = false
      window.isNavigationBarContrastEnforced = false
    }

    WindowCompat.getInsetsController(window, window.decorView).apply {
      isAppearanceLightStatusBars = !isNightMode
      isAppearanceLightNavigationBars = !isNightMode
    }
  }
}
