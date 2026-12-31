package com.tiebaprime.app

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.text.TextUtils
import android.view.Gravity
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/**
 * 百度贴吧原生网页登录页（移动端免手抠凭据）
 *
 * 注意：严禁在日志、Toast 或错误文案中输出任何真实 BDUSS / STOKEN 内容。
 */
class TiebaLoginActivity : ComponentActivity() {

    private lateinit var rootLayout: LinearLayout
    private lateinit var topBarLayout: LinearLayout
    private lateinit var cancelBtn: Button
    private lateinit var titleView: TextView
    private lateinit var switchBtn: Button
    private lateinit var doneBtn: Button
    private lateinit var webView: WebView
    private lateinit var progressBar: ProgressBar
    private lateinit var statusView: TextView
    private var completed = false
    private var stokenSyncStep = 0

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    companion object {
        const val EXTRA_CLEAR_COOKIES = "clear_cookies"
        const val EXTRA_BDUSS = "bduss"
        const val EXTRA_STOKEN = "stoken"
        const val EXTRA_HAS_STOKEN = "has_stoken"

        private const val LOGIN_URL =
            "https://wappass.baidu.com/passport/?login&tpl=tb&u=https%3A%2F%2Ftieba.baidu.com%2F"
        private const val TIEBA_STOKEN_SYNC_URL = "https://tieba.baidu.com/f/user/json_userinfo"
        private const val TIEBA_INDEX_URL = "https://tieba.baidu.com/"
        private const val TIEBA_ORIGIN = "https://tieba.baidu.com/"
        private const val STATUS_DEFAULT = "登录后将自动同步通行证并返回"
        private const val STATUS_SYNCING = "已验证百度账号，正在同步贴吧通行证…"
        private const val STATUS_READY_FALLBACK = "已检测到登录状态，可点击右上角「完成」继续"

        private val COOKIE_ORIGINS = listOf(
            "https://tieba.baidu.com/",
            "https://wappass.baidu.com/",
            "https://passport.baidu.com/",
            "https://baidu.com/"
        )

        private val AUTH_COOKIE_NAMES = listOf(
            "BDUSS",
            "BDUSS_BFESS",
            "STOKEN",
            "PTOKEN",
            "PASSID",
            "BAIDUID",
            "UBI",
            "SAVEUSERID",
            "SBOXTKN"
        )

        private val ALLOWED_LOGIN_HOSTS = setOf(
            "tieba.baidu.com",
            "wappass.baidu.com",
            "passport.baidu.com",
            "tiebac.baidu.com",
            "m.baidu.com",
            "wkstatic.bdimg.com",
            "passport.bdimg.com",
            "ppui-static-wap.cdn.bcebos.com",
            "tb1.bdstatic.com",
            "tb2.bdstatic.com",
            "gss0.bdstatic.com",
            "imgsa.baidu.com",
            "c.tieba.baidu.com"
        )

        private val ALLOWED_LOGIN_ROOT_DOMAINS = listOf(
            "baidu.com",
            "bdimg.com",
            "bdstatic.com",
            "bcebos.com"
        )

        private fun hasExactDomainSuffix(host: String?, baseDomain: String): Boolean {
            if (host.isNullOrBlank()) return false
            val lower = host.lowercase()
            return lower == baseDomain || lower.endsWith(".$baseDomain")
        }

        private fun isAllowedHttpsUri(uri: Uri?): Boolean {
            if (uri == null) return false
            if (uri.scheme?.lowercase() != "https") return false
            if (!uri.userInfo.isNullOrEmpty()) return false
            val host = uri.host?.lowercase() ?: return false
            return host in ALLOWED_LOGIN_HOSTS ||
                ALLOWED_LOGIN_ROOT_DOMAINS.any { domain -> hasExactDomainSuffix(host, domain) }
        }

        private fun isTiebaLandingUri(uri: Uri?): Boolean {
            if (uri == null) return false
            if (uri.scheme?.lowercase() != "https") return false
            if (!uri.userInfo.isNullOrEmpty()) return false
            return hasExactDomainSuffix(uri.host, "tieba.baidu.com")
        }

        private fun isPassportUri(uri: Uri?): Boolean {
            if (uri == null) return false
            if (uri.scheme?.lowercase() != "https") return false
            if (!uri.userInfo.isNullOrEmpty()) return false
            return hasExactDomainSuffix(uri.host, "wappass.baidu.com") ||
                hasExactDomainSuffix(uri.host, "passport.baidu.com")
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        WindowCompat.setDecorFitsSystemWindows(window, false)

        rootLayout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }

        topBarLayout = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }

        fun makeTopBarButton(label: String, onClick: () -> Unit): Button = Button(this).apply {
            text = label
            textSize = 14f
            isAllCaps = false
            maxLines = 1
            isSingleLine = true
            minWidth = 0
            minimumWidth = 0
            minHeight = dp(40)
            minimumHeight = dp(40)
            setPadding(dp(10), 0, dp(10), 0)
            setBackgroundColor(Color.TRANSPARENT)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                dp(40)
            )
            setOnClickListener { onClick() }
        }

        cancelBtn = makeTopBarButton("取消") {
            setResult(RESULT_CANCELED)
            finish()
        }

        titleView = TextView(this).apply {
            text = "登录贴吧"
            textSize = 16f
            maxLines = 1
            isSingleLine = true
            ellipsize = TextUtils.TruncateAt.END
            gravity = Gravity.CENTER
            setPadding(dp(4), 0, dp(4), 0)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }

        switchBtn = makeTopBarButton("重登") {
            clearSessionAndReload()
        }

        doneBtn = makeTopBarButton("完成") {
            if (!tryFinishWithCookies()) {
                Toast.makeText(
                    this@TiebaLoginActivity,
                    "尚未检测到登录状态，请先完成登录后再点完成",
                    Toast.LENGTH_SHORT
                ).show()
            }
        }

        topBarLayout.addView(cancelBtn)
        topBarLayout.addView(titleView)
        topBarLayout.addView(switchBtn)
        topBarLayout.addView(doneBtn)

        statusView = TextView(this).apply {
            text = STATUS_DEFAULT
            textSize = 12f
            setPadding(dp(14), dp(6), dp(14), dp(6))
            gravity = Gravity.CENTER
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }

        progressBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            isIndeterminate = true
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(2)
            )
        }

        webView = WebView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
        }

        configureWebView(webView)
        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (::webView.isInitialized && webView.canGoBack()) {
                        webView.goBack()
                    } else {
                        setResult(RESULT_CANCELED)
                        finish()
                    }
                }
            }
        )
        rootLayout.addView(topBarLayout)
        rootLayout.addView(statusView)
        rootLayout.addView(progressBar)
        rootLayout.addView(webView)
        setContentView(rootLayout)

        applySystemBarsTheme()
        ViewCompat.setOnApplyWindowInsetsListener(rootLayout) { view, windowInsets ->
            val insets = windowInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime()
            )
            view.setPadding(insets.left, insets.top, insets.right, insets.bottom)
            WindowInsetsCompat.CONSUMED
        }
        ViewCompat.requestApplyInsets(rootLayout)

        val cookieManager = CookieManager.getInstance()
        cookieManager.setAcceptCookie(true)
        cookieManager.setAcceptThirdPartyCookies(webView, true)

        val clearCookies = safeGetBooleanExtra(intent, EXTRA_CLEAR_COOKIES, false)
        if (clearCookies) {
            clearSessionAndReload()
        } else {
            webView.loadUrl(LOGIN_URL)
        }
    }

    override fun onResume() {
        super.onResume()
        applySystemBarsTheme()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applySystemBarsTheme(newConfig)
    }

    @Suppress("DEPRECATION")
    private fun applySystemBarsTheme(config: Configuration = resources.configuration) {
        val prefs = getSharedPreferences("tp_ui_prefs", Context.MODE_PRIVATE)
        val isNightMode = when (prefs.getString("theme_mode", "system")) {
            "dark" -> true
            "light" -> false
            else -> (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES
        }
        val rootBgColor = Color.parseColor(if (isNightMode) "#0F1216" else "#F7F8FA")
        val topBarBg = Color.parseColor(if (isNightMode) "#161B22" else "#F7F8FA")
        val titleColor = Color.parseColor(if (isNightMode) "#F2F3F5" else "#1D2129")
        val actionColor = Color.parseColor(if (isNightMode) "#C9CDD4" else "#4E5969")
        val primaryColor = Color.parseColor(if (isNightMode) "#4E8DFF" else "#165DFF")
        val statusBg = Color.parseColor(if (isNightMode) "#1A2332" else "#F0F5FF")
        val statusFg = Color.parseColor(if (isNightMode) "#A9B4C2" else "#4E5969")

        window.decorView.setBackgroundColor(rootBgColor)
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.isStatusBarContrastEnforced = false
            window.isNavigationBarContrastEnforced = false
        }

        if (::rootLayout.isInitialized) {
            rootLayout.setBackgroundColor(rootBgColor)
            topBarLayout.setBackgroundColor(topBarBg)
            titleView.setTextColor(titleColor)
            cancelBtn.setTextColor(actionColor)
            switchBtn.setTextColor(actionColor)
            doneBtn.setTextColor(primaryColor)
            statusView.setBackgroundColor(statusBg)
            statusView.setTextColor(statusFg)
        }

        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = !isNightMode
            isAppearanceLightNavigationBars = !isNightMode
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun configureWebView(target: WebView) {
        with(target.settings) {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            // Note: allowFileAccessFromFileURLs / allowUniversalAccessFromFileURLs were deprecated
            // in API 30 and already default to false on targetSdk >= 16 (minSdk=24, targetSdk=37).
            javaScriptCanOpenWindowsAutomatically = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            userAgentString = userAgentString
                .replace(Regex(""";\s*wv\b""", RegexOption.IGNORE_CASE), "")
                .replace(Regex("""\s{2,}"""), " ")
                .trim()
        }

        target.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView?, newProgress: Int) {
                super.onProgressChanged(view, newProgress)
                progressBar.visibility =
                    if (newProgress in 1..99) android.view.View.VISIBLE else android.view.View.GONE
            }
        }

        target.webViewClient = object : WebViewClient() {
            override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
                super.onPageStarted(view, url, favicon)
                progressBar.visibility = android.view.View.VISIBLE
            }

            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?
            ): Boolean {
                val req = request ?: return true
                val uri = req.url ?: return true
                val scheme = uri.scheme?.lowercase() ?: return true

                // Strictly reject non-https or userinfo-bearing URIs inside the login WebView.
                if (scheme != "https" || !uri.userInfo.isNullOrEmpty() || uri.host.isNullOrBlank()) {
                    return true
                }

                if (isAllowedHttpsUri(uri)) {
                    return false
                }

                // External links may only launch on explicit main-frame user gesture.
                if (req.isForMainFrame && req.hasGesture()) {
                    runCatching {
                        startActivity(Intent(Intent.ACTION_VIEW, uri))
                    }
                }
                return true
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                super.onPageFinished(view, url)
                progressBar.visibility = android.view.View.GONE
                CookieManager.getInstance().flush()
                if (!completed) {
                    handlePageFinishedAuthCheck(view, url)
                }
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun safeGetBooleanExtra(
        intent: Intent?,
        key: String,
        defaultValue: Boolean = false
    ): Boolean =
        runCatching {
            intent?.extras?.get(key) as? Boolean ?: defaultValue
        }.getOrDefault(defaultValue)

    private fun expireBaiduAuthCookies(cookieManager: CookieManager) {
        for (origin in COOKIE_ORIGINS) {
            val host = runCatching { Uri.parse(origin).host }.getOrNull() ?: continue
            for (name in AUTH_COOKIE_NAMES) {
                cookieManager.setCookie(
                    origin,
                    "$name=; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Secure"
                )
                cookieManager.setCookie(
                    origin,
                    "$name=; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT"
                )
                cookieManager.setCookie(
                    origin,
                    "$name=; Domain=.$host; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Secure"
                )
                cookieManager.setCookie(
                    origin,
                    "$name=; Domain=.$host; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT"
                )
            }
        }
    }

    private fun purgeWebViewAuthData() {
        val cookieManager = CookieManager.getInstance()
        // Explicitly expire Baidu auth cookies, then wipe all WebView cookies and flush to disk
        // so BDUSS/STOKEN cannot remain in WebView's plaintext cookie SQLite DB after login.
        expireBaiduAuthCookies(cookieManager)
        cookieManager.removeAllCookies {
            cookieManager.flush()
        }
        cookieManager.flush()
        runCatching { WebStorage.getInstance().deleteAllData() }
        if (::webView.isInitialized) {
            runCatching {
                webView.stopLoading()
                webView.clearFormData()
                webView.clearHistory()
                webView.clearCache(true)
            }
        }
    }

    private fun clearSessionAndReload() {
        completed = false
        stokenSyncStep = 0
        statusView.text = STATUS_DEFAULT
        progressBar.visibility = android.view.View.VISIBLE
        val cookieManager = CookieManager.getInstance()
        // Scoped cleanup: expire only Baidu login cookies instead of wiping unrelated WebView state.
        expireBaiduAuthCookies(cookieManager)
        cookieManager.flush()
        runCatching { WebStorage.getInstance().deleteAllData() }
        runOnUiThread {
            webView.clearFormData()
            webView.clearHistory()
            webView.clearCache(true)
            webView.loadUrl(LOGIN_URL)
        }
    }

    private fun handlePageFinishedAuthCheck(view: WebView?, url: String?) {
        CookieManager.getInstance().flush()
        val (bduss, stoken) = extractCookies()
        if (bduss.isNullOrBlank()) {
            return
        }
        val uri = if (url.isNullOrBlank()) null else runCatching { Uri.parse(url) }.getOrNull()
        if (!stoken.isNullOrBlank()) {
            statusView.text = STATUS_SYNCING
            finishWithCredentials(bduss, stoken)
            return
        }
        // 已拿到 BDUSS 但 tieba.baidu.com 域尚未种下 STOKEN 时：
        // 百度 passport v3/login/api/auth 无法仅凭 BDUSS 换出贴吧 STOKEN（会返回 errno=2），
        // 必须趁 WebView 仍持有 PTOKEN 等登录态 Cookie，主动跳转贴吧域完成 SSO 同步！
        if (stokenSyncStep == 0) {
            stokenSyncStep = 1
            statusView.text = STATUS_SYNCING
            progressBar.visibility = android.view.View.VISIBLE
            view?.loadUrl(TIEBA_STOKEN_SYNC_URL)
            return
        }
        if (stokenSyncStep == 1 && !isTiebaLandingUri(uri)) {
            stokenSyncStep = 2
            statusView.text = STATUS_SYNCING
            progressBar.visibility = android.view.View.VISIBLE
            view?.loadUrl(TIEBA_INDEX_URL)
            return
        }
        if (isTiebaLandingUri(uri)) {
            statusView.text = STATUS_READY_FALLBACK
        }
    }

    private fun cleanCookieValue(raw: String, prefix: String): String {
        var value = raw.trim().replace("\r", "").replace("\n", "").trim()
        if (value.length >= 2 &&
            ((value.startsWith('"') && value.endsWith('"')) ||
                (value.startsWith('\'') && value.endsWith('\'')))
        ) {
            value = value.substring(1, value.length - 1).trim()
        }
        val expectedPrefix = "$prefix="
        if (value.startsWith(expectedPrefix, ignoreCase = true)) {
            value = value.substring(expectedPrefix.length).trim()
        }
        if (value.equals("deleted", ignoreCase = true)) {
            return ""
        }
        return value
    }

    private fun extractCookies(): Pair<String?, String?> {
        val cookieManager = CookieManager.getInstance()
        var bestPrimaryBduss: String? = null
        var bestBfessBduss: String? = null
        var tiebaStoken: String? = null
        val seenPrimaryBduss = mutableSetOf<String>()
        val seenBfessBduss = mutableSetOf<String>()

        // BDUSS 在 *.baidu.com 共享，优先取真正的 BDUSS（而非 BDUSS_BFESS）；
        // STOKEN 严格按子域名隔离，只能从 tieba.baidu.com 提取，绝不从 wappass/passport 混采。
        for (origin in COOKIE_ORIGINS) {
            val raw = cookieManager.getCookie(origin) ?: continue
            val isTiebaOrigin = origin == TIEBA_ORIGIN
            var originBduss: String? = null
            var originBfess: String? = null
            var originStoken: String? = null
            for (part in raw.split(';')) {
                val idx = part.indexOf('=')
                if (idx <= 0) continue
                val key = part.substring(0, idx).trim()
                val rawValue = part.substring(idx + 1)
                when (key) {
                    "BDUSS" -> if (originBduss == null) {
                        val cleaned = cleanCookieValue(rawValue, "BDUSS")
                        if (cleaned.isNotEmpty()) originBduss = cleaned
                    }
                    "BDUSS_BFESS" -> if (originBfess == null) {
                        val cleaned = cleanCookieValue(rawValue, "BDUSS_BFESS")
                        if (cleaned.isNotEmpty()) originBfess = cleaned
                    }
                    "STOKEN" -> if (isTiebaOrigin && originStoken == null) {
                        val cleaned = cleanCookieValue(rawValue, "STOKEN")
                        if (cleaned.isNotEmpty()) originStoken = cleaned
                    }
                }
            }
            if (!originBduss.isNullOrBlank()) {
                seenPrimaryBduss.add(originBduss)
                if (bestPrimaryBduss == null || isTiebaOrigin) {
                    bestPrimaryBduss = originBduss
                }
            }
            if (!originBfess.isNullOrBlank()) {
                seenBfessBduss.add(originBfess)
                if (bestBfessBduss == null || isTiebaOrigin) {
                    bestBfessBduss = originBfess
                }
            }
            if (isTiebaOrigin && !originStoken.isNullOrBlank()) {
                tiebaStoken = originStoken
            }
        }

        val resolvedBduss = if (seenPrimaryBduss.isNotEmpty()) {
            // Refuse ambiguous state if conflicting BDUSS values exist across Baidu origins.
            if (seenPrimaryBduss.size > 1) return Pair(null, null)
            bestPrimaryBduss
        } else {
            if (seenBfessBduss.size > 1) return Pair(null, null)
            bestBfessBduss
        }
        return Pair(resolvedBduss, tiebaStoken)
    }

    private fun finishWithCredentials(bduss: String, stoken: String?) {
        completed = true
        val resultIntent = Intent().apply {
            putExtra(EXTRA_BDUSS, bduss)
            putExtra(EXTRA_STOKEN, stoken ?: "")
            putExtra(EXTRA_HAS_STOKEN, !stoken.isNullOrBlank())
        }
        setResult(RESULT_OK, resultIntent)
        purgeWebViewAuthData()
        finish()
    }

    private fun tryFinishWithCookies(): Boolean {
        val (bduss, stoken) = extractCookies()
        if (bduss.isNullOrBlank()) {
            return false
        }
        finishWithCredentials(bduss, stoken)
        return true
    }

    override fun onDestroy() {
        (webView.parent as? ViewGroup)?.removeView(webView)
        webView.stopLoading()
        webView.destroy()
        super.onDestroy()
    }
}
