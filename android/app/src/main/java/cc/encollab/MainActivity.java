package cc.encollab;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.view.View;
import android.view.WindowManager;
import android.webkit.*;
import android.widget.TextView;
import java.io.ByteArrayInputStream;
import java.security.SecureRandom;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public final class MainActivity extends Activity {
    private static final ExecutorService STARTUP = Executors.newSingleThreadExecutor();
    private static final int PICK = 42;
    private static final String SECRET = newSecret();
    private static int port; // accessed only by STARTUP
    private WebView browser;
    private ValueCallback<Uri[]> pending;

    private static native int startClient(String directory, String token);

    private static String newSecret() {
        byte[] random = new byte[32];
        new SecureRandom().nextBytes(random);
        StringBuilder hex = new StringBuilder();
        for (byte b : random) hex.append(String.format(java.util.Locale.ROOT, "%02x", b & 255));
        return hex.toString();
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        message("Starting Encollab…");
        String directory = getNoBackupFilesDir().getAbsolutePath();
        STARTUP.execute(() -> {
            try {
                if (port == 0) {
                    System.loadLibrary("encollab_android");
                    port = startClient(directory, SECRET);
                }
                int bound = port;
                runOnUiThread(() -> {
                    if (isFinishing() || isDestroyed()) return;
                    if (bound > 0) openClient(bound);
                    else message("Could not start the local client. Restart Encollab.");
                });
            } catch (LinkageError e) {
                runOnUiThread(() -> message("Native client unavailable for this device."));
            }
        });
    }

    private void message(String text) {
        TextView status = new TextView(this);
        status.setGravity(android.view.Gravity.CENTER);
        status.setText(text);
        setContentView(status);
    }

    private void openClient(int bound) {
        String root = "http://127.0.0.1:" + bound + "/";
        WebView view = new WebView(this);
        browser = view;
        view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        view.setOnApplyWindowInsetsListener((v, insets) -> {
            v.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            return insets;
        });
        WebSettings settings = view.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setCacheMode(WebSettings.LOAD_NO_CACHE);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        view.setWebViewClient(new WebViewClient() {
            private boolean local(Uri uri) {
                return "http".equals(uri.getScheme()) && "127.0.0.1".equals(uri.getHost())
                    && uri.getPort() == bound && uri.getUserInfo() == null;
            }
            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest req) {
                return !local(req.getUrl());
            }
            @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest req) {
                if (local(req.getUrl())) return null;
                return new WebResourceResponse("text/plain", "utf-8", 403, "Forbidden",
                    null, new ByteArrayInputStream(new byte[0]));
            }
        });
        view.setWebChromeClient(new WebChromeClient() {
            @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> callback,
                    FileChooserParams params) {
                if (pending != null) return false;
                pending = callback;
                Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE,
                        params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
                try {
                    startActivityForResult(pick, PICK);
                } catch (android.content.ActivityNotFoundException e) {
                    pending = null;
                    callback.onReceiveValue(null);
                }
                return true;
            }
        });
        setContentView(view);
        CookieManager cookies = CookieManager.getInstance();
        cookies.setAcceptCookie(true);
        cookies.setAcceptThirdPartyCookies(view, false);
        cookies.setCookie(root, "encollab_android=" + SECRET + "; Path=/; HttpOnly; SameSite=Lax",
            ok -> {
                if (browser != view) return;
                if (ok) view.loadUrl(root);
                else message("Could not establish a private local session.");
            });
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK || pending == null) return;
        ValueCallback<Uri[]> callback = pending;
        pending = null;
        Uri[] selected = null;
        if (result == RESULT_OK && data != null) {
            android.content.ClipData clips = data.getClipData();
            if (clips != null) {
                selected = new Uri[clips.getItemCount()];
                for (int i = 0; i < selected.length; i++) selected[i] = clips.getItemAt(i).getUri();
            } else if (data.getData() != null) {
                selected = new Uri[]{data.getData()};
            }
        }
        if (selected != null) {
            for (Uri uri : selected) {
                if (uri == null || !"content".equals(uri.getScheme())) {
                    callback.onReceiveValue(null);
                    return;
                }
            }
        }
        callback.onReceiveValue(selected);
    }

    @Override public void onBackPressed() {
        if (browser != null && browser.canGoBack()) browser.goBack();
        else super.onBackPressed();
    }

    @Override protected void onDestroy() {
        if (pending != null) pending.onReceiveValue(null);
        if (browser != null) {
            if (browser.getParent() instanceof android.view.ViewGroup parent) parent.removeView(browser);
            browser.destroy();
            browser = null;
        }
        super.onDestroy();
    }
}
