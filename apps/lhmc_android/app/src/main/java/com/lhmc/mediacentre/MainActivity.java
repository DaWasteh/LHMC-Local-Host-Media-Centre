package com.lhmc.mediacentre;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.DownloadManager;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.net.Uri;
import android.net.nsd.NsdManager;
import android.net.nsd.NsdServiceInfo;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.webkit.CookieManager;
import android.webkit.DownloadListener;
import android.webkit.JavascriptInterface;
import android.webkit.URLUtil;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.Toast;
import android.window.OnBackInvokedDispatcher;

import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.URL;
import java.util.LinkedHashSet;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * LHMC Universal Android App (Android 7.0 – 16 / minSdk 24 – targetSdk 35).
 * Runs natively on Android smartphones, tablets, and Android TV / Google TV.
 * Features mDNS (_lhmc._tcp.) LAN auto-discovery, full-screen landscape video,
 * EPUB/photo downloads, native Back gesture integration, and zero browser chrome.
 */
public class MainActivity extends Activity {

    private static final String PREFS = "lhmc_android_prefs";
    private static final String KEY_SERVER_URL = "server_url";
    private static final String DEFAULT_SERVER_URL = "http://192.168.1.100:8484";
    private static final String MDNS_SERVICE_TYPE = "_lhmc._tcp.";

    private FrameLayout rootLayout;
    private WebView webView;
    private View customVideoView;
    private WebChromeClient.CustomViewCallback customViewCallback;
    private boolean videoJsFullscreen = false;

    private NsdManager nsdManager;
    private NsdManager.DiscoveryListener discoveryListener;
    private final Set<String> discoveredUrls = new LinkedHashSet<>();
    private final ExecutorService executor = Executors.newSingleThreadExecutor();
    private final Handler mainHandler = new Handler(Looper.getMainLooper());

    private boolean isShowingApp = false;
    private long lastBackPressMs = 0L;

    @SuppressLint("SetJavaScriptEnabled")
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        Window w = getWindow();
        w.setStatusBarColor(Color.parseColor("#050507"));
        w.setNavigationBarColor(Color.parseColor("#050507"));

        rootLayout = new FrameLayout(this);
        rootLayout.setBackgroundColor(Color.parseColor("#050507"));

        // Android 15/16/17 enforces edge-to-edge: pad rootLayout cleanly with systemBars + displayCutout
        // when not in fullscreen video so Topbar, Modal close buttons & EPUB Reader never sit behind the notch/status bar!
        rootLayout.setOnApplyWindowInsetsListener((v, insets) -> {
            if (customVideoView != null || videoJsFullscreen) {
                v.setPadding(0, 0, 0, 0);
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                android.graphics.Insets bars = insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()
                );
                v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            } else {
                v.setPadding(
                        insets.getSystemWindowInsetLeft(),
                        insets.getSystemWindowInsetTop(),
                        insets.getSystemWindowInsetRight(),
                        insets.getSystemWindowInsetBottom()
                );
            }
            return insets;
        });

        webView = new WebView(this);
        webView.setBackgroundColor(Color.parseColor("#050507"));
        webView.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));

        WebSettings s = webView.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setDatabaseEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setUseWideViewPort(true);
        s.setLoadWithOverviewMode(true);
        s.setAllowContentAccess(true);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);
        s.setCacheMode(WebSettings.LOAD_DEFAULT);

        CookieManager.getInstance().setAcceptCookie(true);
        CookieManager.getInstance().setAcceptThirdPartyCookies(webView, true);

        webView.addJavascriptInterface(new LhmcAndroidBridge(), "LHMCAndroid");

        webView.setWebViewClient(new WebViewClient() {
            @Override
            public void onPageFinished(WebView view, String url) {
                if (url != null && !url.startsWith("about:") && !url.startsWith("data:")) {
                    isShowingApp = true;
                }
            }

            @Override
            public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
                if (request != null && request.isForMainFrame()) {
                    isShowingApp = false;
                    showLauncherScreen("Heimserver nicht erreichbar (" + getSavedServerUrl() + ")");
                }
            }
        });

        webView.setWebChromeClient(new WebChromeClient() {
            @Override
            public void onShowCustomView(View view, CustomViewCallback callback) {
                if (customVideoView != null) {
                    callback.onCustomViewHidden();
                    return;
                }
                customVideoView = view;
                customViewCallback = callback;
                webView.setVisibility(View.GONE);
                rootLayout.addView(customVideoView, new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        Gravity.CENTER
                ));
                setImmersiveMode(true);
                rootLayout.setPadding(0, 0, 0, 0);
                rootLayout.requestApplyInsets();
            }

            @Override
            public void onHideCustomView() {
                exitCustomVideoView();
            }
        });

        webView.setDownloadListener(new DownloadListener() {
            @Override
            public void onDownloadStart(String url, String userAgent, String contentDisposition, String mimeType, long contentLength) {
                try {
                    String fileName = URLUtil.guessFileName(url, contentDisposition, mimeType);
                    DownloadManager.Request req = new DownloadManager.Request(Uri.parse(url));
                    req.setMimeType(mimeType);
                    req.setTitle(fileName);
                    req.setDescription("LHMC Download");
                    req.setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED);
                    req.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, fileName);
                    DownloadManager dm = (DownloadManager) getSystemService(Context.DOWNLOAD_SERVICE);
                    if (dm != null) {
                        dm.enqueue(req);
                        Toast.makeText(MainActivity.this, "Download gestartet: " + fileName, Toast.LENGTH_SHORT).show();
                    }
                } catch (Exception e) {
                    Toast.makeText(MainActivity.this, "Download fehlgeschlagen", Toast.LENGTH_SHORT).show();
                }
            }
        });

        rootLayout.addView(webView);
        setContentView(rootLayout);

        // Must be called AFTER setContentView so DecorView exists (Android 11–17)!
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController ic = getWindow().getInsetsController();
            if (ic != null) {
                ic.setSystemBarsAppearance(0, WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS);
                ic.setSystemBarsAppearance(0, WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
            }
        }
        rootLayout.requestApplyInsets();

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                    this::handleBackAction
            );
        }

        startMdnsDiscovery();
        connectToServer(getSavedServerUrl());
    }

    private boolean isAndroidTv() {
        return getPackageManager().hasSystemFeature(PackageManager.FEATURE_LEANBACK);
    }

    private String getSavedServerUrl() {
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        return normalizeUrl(prefs.getString(KEY_SERVER_URL, DEFAULT_SERVER_URL));
    }

    private void saveServerUrl(String url) {
        getSharedPreferences(PREFS, MODE_PRIVATE)
                .edit()
                .putString(KEY_SERVER_URL, normalizeUrl(url))
                .apply();
    }

    private String normalizeUrl(String raw) {
        String s = raw == null ? "" : raw.trim().replaceAll("/+$", "");
        if (s.isEmpty()) return DEFAULT_SERVER_URL;
        if (!s.startsWith("http://") && !s.startsWith("https://")) {
            s = "http://" + s;
        }
        return s;
    }

    private void connectToServer(final String rawUrl) {
        final String base = normalizeUrl(rawUrl);
        saveServerUrl(base);
        showLauncherScreen("Verbinde mit " + base + " ...");

        executor.execute(() -> {
            boolean ok = checkHealth(base);
            if (!ok) {
                // Also try any mDNS-discovered server in the LAN!
                for (String candidate : discoveredUrls) {
                    if (!candidate.equals(base) && checkHealth(candidate)) {
                        saveServerUrl(candidate);
                        final String target = candidate + (isAndroidTv() ? "/?tv=1" : "/");
                        mainHandler.post(() -> webView.loadUrl(target));
                        return;
                    }
                }
            }
            if (ok) {
                final String target = base + (isAndroidTv() ? "/?tv=1" : "/");
                mainHandler.post(() -> webView.loadUrl(target));
            } else {
                mainHandler.post(() -> showLauncherScreen(
                        "Server unter " + base + " nicht erreichbar. Bitte Start.bat am PC prüfen oder IP anpassen."
                ));
            }
        });
    }

    private boolean checkHealth(String baseUrl) {
        HttpURLConnection conn = null;
        try {
            URL u = new URL(baseUrl + "/api/v1/health");
            conn = (HttpURLConnection) u.openConnection();
            conn.setConnectTimeout(2200);
            conn.setReadTimeout(2200);
            conn.setRequestMethod("GET");
            int code = conn.getResponseCode();
            return code >= 200 && code < 300;
        } catch (Exception ignored) {
            return false;
        } finally {
            if (conn != null) conn.disconnect();
        }
    }

    private void showLauncherScreen(String statusMessage) {
        String safeUrl = getSavedServerUrl().replace("\"", "").replace("<", "");
        String safeMsg = (statusMessage == null ? "" : statusMessage).replace("<", "&lt;").replace(">", "&gt;");

        StringBuilder discHtml = new StringBuilder();
        synchronized (discoveredUrls) {
            for (String u : discoveredUrls) {
                String clean = u.replace("'", "").replace("<", "");
                discHtml.append("<button class=\"disc-btn\" onclick=\"LHMCAndroid.connect('")
                        .append(clean).append("')\">⚡ Gefunden: ").append(clean).append("</button>");
            }
        }

        String html = "<!doctype html><html lang='de'><head><meta charset='UTF-8'/>"
                + "<meta name='viewport' content='width=device-width,initial-scale=1'/>"
                + "<style>"
                + "*{box-sizing:border-box;margin:0;padding:0}"
                + "html,body{min-height:100vh;background:#050507;color:#f5f6fa;font-family:sans-serif;display:flex;align-items:center;justify-content:center;padding:20px}"
                + ".card{width:100%;max-width:440px;padding:28px 24px;border-radius:18px;background:#10131d;border:1px solid rgba(255,255,255,0.12);text-align:center}"
                + "h1{font-size:1.55rem;font-weight:800;margin-bottom:8px}"
                + ".msg{font-size:0.9rem;color:#93c5fd;margin-bottom:18px;line-height:1.45}"
                + "input{width:100%;height:46px;border-radius:10px;border:1.5px solid rgba(255,255,255,0.22);background:#07090f;color:#fff;font-size:0.98rem;text-align:center;margin-bottom:12px;padding:0 12px}"
                + "button{width:100%;height:46px;border-radius:10px;border:none;background:#e50914;color:#fff;font-size:0.96rem;font-weight:700;margin-bottom:8px}"
                + ".disc-btn{background:#182032;border:1px solid rgba(56,189,248,0.45);color:#bae6fd}"
                + ".hint{margin-top:12px;font-size:0.78rem;color:#7b8499;line-height:1.4}"
                + "</style></head><body><div class='card'>"
                + "<h1>LHMC Media Centre</h1>"
                + "<div class='msg'>" + safeMsg + "</div>"
                + "<input id='u' type='url' value='" + safeUrl + "' placeholder='http://192.168.1.100:8484'/>"
                + "<button onclick=\"LHMCAndroid.connect(document.getElementById('u').value)\">Verbinden</button>"
                + discHtml
                + "<div class='hint'>100 % lokal im eigenen WLAN · mDNS Auto-Discovery aktiv</div>"
                + "</div></body></html>";

        webView.loadDataWithBaseURL("about:blank", html, "text/html", "UTF-8", null);
    }

    private void startMdnsDiscovery() {
        try {
            nsdManager = (NsdManager) getSystemService(Context.NSD_SERVICE);
            if (nsdManager == null) return;
            discoveryListener = new NsdManager.DiscoveryListener() {
                @Override public void onDiscoveryStarted(String regType) {}
                @Override public void onServiceFound(NsdServiceInfo service) {
                    if (service.getServiceType() != null && service.getServiceType().contains("_lhmc")) {
                        nsdManager.resolveService(service, new NsdManager.ResolveListener() {
                            @Override public void onResolveFailed(NsdServiceInfo si, int code) {}
                            @Override public void onServiceResolved(NsdServiceInfo si) {
                                InetAddress host = si.getHost();
                                int port = si.getPort();
                                if (host != null && port > 0) {
                                    String ip = host.getHostAddress();
                                    if (ip != null && !ip.contains(":")) {
                                        String found = "http://" + ip + ":" + port;
                                        synchronized (discoveredUrls) {
                                            discoveredUrls.add(found);
                                        }
                                        if (!isShowingApp) {
                                            mainHandler.post(() -> connectToServer(found));
                                        }
                                    }
                                }
                            }
                        });
                    }
                }
                @Override public void onServiceLost(NsdServiceInfo service) {}
                @Override public void onDiscoveryStopped(String serviceType) {}
                @Override public void onStartDiscoveryFailed(String serviceType, int errorCode) {}
                @Override public void onStopDiscoveryFailed(String serviceType, int errorCode) {}
            };
            nsdManager.discoverServices(MDNS_SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, discoveryListener);
        } catch (Exception ignored) {
            // mDNS optional; manual IP always works
        }
    }

    private void exitCustomVideoView() {
        if (customVideoView == null) return;
        videoJsFullscreen = false;
        setImmersiveMode(false);
        rootLayout.removeView(customVideoView);
        customVideoView = null;
        webView.setVisibility(View.VISIBLE);
        if (customViewCallback != null) {
            customViewCallback.onCustomViewHidden();
            customViewCallback = null;
        }
        setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
        rootLayout.requestApplyInsets();
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (rootLayout != null) {
            rootLayout.requestApplyInsets();
        }
    }

    @SuppressWarnings("deprecation")
    private void setImmersiveMode(boolean enabled) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController ctrl = getWindow().getInsetsController();
            if (ctrl != null) {
                if (enabled) {
                    ctrl.hide(WindowInsets.Type.statusBars() | WindowInsets.Type.navigationBars());
                    ctrl.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                } else {
                    ctrl.show(WindowInsets.Type.statusBars() | WindowInsets.Type.navigationBars());
                }
            }
        } else {
            View decor = getWindow().getDecorView();
            if (enabled) {
                decor.setSystemUiVisibility(
                        View.SYSTEM_UI_FLAG_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                                | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                );
            } else {
                decor.setSystemUiVisibility(View.SYSTEM_UI_FLAG_VISIBLE);
            }
        }
    }

    private void handleBackAction() {
        if (customVideoView != null) {
            exitCustomVideoView();
            return;
        }
        if (isShowingApp) {
            // Ask LHMC Web UI to close open PIN / Reader / Player / Lightbox / Account / Detail overlay first,
            // or step back to Start tab before exiting on double-Back!
            webView.evaluateJavascript(
                    "(function(){"
                            + "var pin=document.getElementById('pin-backdrop');"
                            + "if(pin&&!pin.classList.contains('hidden')){pin.classList.add('hidden');return 'handled';}"
                            + "var er=document.getElementById('epub-reader-overlay');"
                            + "if(er){var b=document.getElementById('er-close');if(b){b.click();return 'handled';}}"
                            + "var vo=document.getElementById('video-overlay');"
                            + "if(vo&&!vo.classList.contains('hidden')){"
                            + "var sp=document.getElementById('vp-settings-popover');"
                            + "if(sp&&!sp.classList.contains('hidden')){var sc=document.getElementById('vp-settings-close');if(sc){sc.click();return 'handled';}}"
                            + "var c=document.getElementById('vp-close');if(c){c.click();return 'handled';}}"
                            + "var np=document.getElementById('music-now-playing');"
                            + "if(np&&!np.classList.contains('hidden')){var nm=document.getElementById('np-minimize');if(nm){nm.click();return 'handled';}}"
                            + "var lb=document.getElementById('lightbox-overlay');"
                            + "if(lb&&!lb.classList.contains('hidden')){var lc=document.getElementById('lb-close');if(lc){lc.click();return 'handled';}}"
                            + "var ac=document.getElementById('account-backdrop');"
                            + "if(ac&&!ac.classList.contains('hidden')){ac.classList.add('hidden');return 'handled';}"
                            + "var dt=document.getElementById('detail-backdrop');"
                            + "if(dt&&!dt.classList.contains('hidden')){var dc=document.querySelector('#dt-close,#fr-close,#bg-close');if(dc){dc.click();return 'handled';}}"
                            + "var activeTab=document.querySelector('.nav-tab.active');"
                            + "var homeTab=document.querySelector('.nav-tab');"
                            + "if(activeTab&&homeTab&&activeTab!==homeTab){homeTab.click();return 'handled';}"
                            + "return 'root';"
                            + "})()",
                    value -> {
                        if (value != null && value.contains("handled")) {
                            return;
                        }
                        long now = System.currentTimeMillis();
                        if (now - lastBackPressMs < 2000) {
                            finish();
                        } else {
                            lastBackPressMs = now;
                            Toast.makeText(MainActivity.this, "Nochmal Zurück zum Beenden", Toast.LENGTH_SHORT).show();
                        }
                    }
            );
        } else {
            finish();
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        handleBackAction();
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU
                && event.getKeyCode() == KeyEvent.KEYCODE_BACK
                && event.getAction() == KeyEvent.ACTION_UP) {
            handleBackAction();
            return true;
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    protected void onDestroy() {
        if (nsdManager != null && discoveryListener != null) {
            try { nsdManager.stopServiceDiscovery(discoveryListener); } catch (Exception ignored) {}
        }
        executor.shutdownNow();
        super.onDestroy();
    }

    private class LhmcAndroidBridge {
        @JavascriptInterface
        public void connect(final String url) {
            mainHandler.post(() -> connectToServer(url));
        }

        @JavascriptInterface
        public void openServerSetup() {
            mainHandler.post(() -> {
                isShowingApp = false;
                showLauncherScreen("Server-Adresse ändern:");
            });
        }

        @JavascriptInterface
        public void enterVideoFullscreen() {
            mainHandler.post(() -> {
                videoJsFullscreen = true;
                // Keep natural sensor rotation (UNSPECIFIED) so phone & tablet rotate freely
                // with the device both during and after video playback!
                setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
                setImmersiveMode(true);
                rootLayout.setPadding(0, 0, 0, 0);
                rootLayout.requestApplyInsets();
            });
        }

        @JavascriptInterface
        public void exitVideoFullscreen() {
            mainHandler.post(() -> {
                videoJsFullscreen = false;
                setImmersiveMode(false);
                setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
                rootLayout.requestApplyInsets();
            });
        }
    }
}
