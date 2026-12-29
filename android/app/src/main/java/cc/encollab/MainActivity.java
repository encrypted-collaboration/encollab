package cc.encollab;

import android.net.Uri;
import android.view.View;
import android.view.WindowManager;
import android.webkit.*;
import android.widget.TextView;
import java.io.ByteArrayInputStream;
import android.content.*;
import android.os.*;
import android.app.*;

public final class MainActivity extends Activity implements ServiceConnection {
    private static final int PICK = 42, NOTIFY = 43;
    private static final int SAVE = 44;
    private String download;
    private static final int CAMERA = 45;
    private PermissionRequest pendingCamera;
    private WebView browser;
    private ValueCallback<Uri[]> pending;
    private ClientService service;
    private boolean bound;
    private String root, target = "";
    private int requested;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        message("Starting Encollab…");
        requested = state == null ? 0 : state.getInt("requested");
        navigate(getIntent());
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        state.putInt("requested", requested);
        super.onSaveInstanceState(state);
    }

    @Override protected void onStart() {
        super.onStart();
        bound = bindService(new Intent(this, ClientService.class), this, BIND_AUTO_CREATE);
        if (!bound) message("Could not bind to the local client.");
    }

    @Override protected void onStop() {
        if (service != null) service.detach(this);
        service = null;
        if (bound) unbindService(this);
        bound = false;
        super.onStop();
    }

    @Override public void onServiceConnected(ComponentName name, IBinder binder) {
        service = ((ClientService.Local)binder).service();
        service.attach(this);
        if (requested > 0 && getSystemService(NotificationManager.class).areNotificationsEnabled()) {
            service.choose(requested);
            requested = 0;
        }
    }

    @Override public void onServiceDisconnected(ComponentName name) { service = null; }

    void clientReady(int port) {
        if (port == 0) message("Could not start the local client. Restart Encollab.");
        else if (browser == null) openClient(port);
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        navigate(intent);
    }

    private boolean isApiDownload(String url) {
        return url.startsWith(root) && url.substring(root.length()).matches("(?:a/[a-f0-9]{32}/)?api/.*");
    }

    private void navigate(Intent intent) {
        String route = intent.getStringExtra("route");
        if (route == null || !route.matches("(?:/a/[a-f0-9]{32})?/(?:#/[A-Za-z0-9._~%+-]+/chat/[A-Za-z0-9._~%+-]+(?:/thread/[A-Za-z0-9._~%+-]+)?)?")) return;
        target = route.substring(1);
        if (browser != null && browser.getUrl() != null) {
            // A notification from another account must navigate to its full
            // scoped URL, even if both pages currently have the same fragment.
            browser.loadUrl(root + target);
        }
    }

    boolean reading(String route) {
        if (!hasWindowFocus() || browser == null || browser.getUrl() == null) return false;
        Uri page = Uri.parse(browser.getUrl());
        int hash = route.indexOf('#');
        if (hash < 0 || !route.substring(0, hash).equals(page.getPath())) return false;
        String active = page.getEncodedFragment();
        if (active == null) return false;
        String[] here = active.split("/", -1);
        String[] there = route.substring(hash + 1).split("/", -1);
        if (here.length < there.length) return false;
        for (int i = 0; i < there.length; i++) {
            if (!Uri.decode(here[i]).equals(Uri.decode(there[i]))) return false;
        }
        return true;
    }

    private void notificationSettings() {
        if (service == null) return;
        new AlertDialog.Builder(this).setTitle("Android notifications")
            .setSingleChoiceItems(new String[]{"Off", "While open", "Keep connected in background"},
                service.mode(), (dialog, choice) -> {
                    dialog.dismiss();
                    if (service == null) return;
                    requested = 0;
                    if (choice == 0 || getSystemService(NotificationManager.class).areNotificationsEnabled()) {
                        service.choose(choice);
                    } else if (Build.VERSION.SDK_INT >= 33 &&
                            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) !=
                            android.content.pm.PackageManager.PERMISSION_GRANTED) {
                        requested = choice;
                        requestPermissions(new String[]{android.Manifest.permission.POST_NOTIFICATIONS}, NOTIFY);
                    } else {
                        requested = choice;
                        startActivity(new Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, getPackageName()));
                    }
                }).setNegativeButton("Cancel", null).show();
    }

    @Override public void onRequestPermissionsResult(int code, String[] names, int[] grants) {
        super.onRequestPermissionsResult(code, names, grants);
        if (code == CAMERA) {
            PermissionRequest req = pendingCamera;
            pendingCamera = null;
            if (req != null) {
                if (grants.length > 0 && grants[0] == android.content.pm.PackageManager.PERMISSION_GRANTED
                        && localVideo(req)) req.grant(new String[]{PermissionRequest.RESOURCE_VIDEO_CAPTURE});
                else req.deny();
            }
            return;
        }
        if (code != NOTIFY) return;
        if (grants.length == 0 || grants[0] != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            requested = 0;
            android.widget.Toast.makeText(this, "Enable notifications in Android app settings", 1).show();
        } else if (service != null && requested > 0) {
            service.choose(requested);
            requested = 0;
        }
    }

    private void message(String text) {
        TextView status = new TextView(this);
        status.setGravity(android.view.Gravity.CENTER);
        status.setText(text);
        setContentView(status);
    }

    private boolean localVideo(PermissionRequest req) {
        String[] resources = req.getResources();
        return browser != null && root != null && root.equals(req.getOrigin().toString().replaceAll("/+$", "") + "/")
                && resources.length == 1 && PermissionRequest.RESOURCE_VIDEO_CAPTURE.equals(resources[0]);
    }

    private void openClient(int bound) {
        root = "http://127.0.0.1:" + bound + "/";
        WebView view = new WebView(this);
        browser = view;
        view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        view.setOnApplyWindowInsetsListener((v, insets) -> {
            v.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            return insets;
        });
        WebSettings settings = view.getSettings();
        settings.setUserAgentString(settings.getUserAgentString() + " EncollabAndroid/1");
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
                if (req.isForMainFrame() && local(req.getUrl())
                        && "/android-notifications".equals(req.getUrl().getPath())) {
                    notificationSettings();
                    return true;
                }
                return !local(req.getUrl());
            }
            @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest req) {
                if (local(req.getUrl())) return null;
                return new WebResourceResponse("text/plain", "utf-8", 403, "Forbidden",
                    null, new ByteArrayInputStream(new byte[0]));
            }
        });
        view.setDownloadListener((url, agent, disposition, mime, length) -> {
            if (download != null || !isApiDownload(url)) return;
            Uri uri = Uri.parse(url);
            String path = uri.getPath().replaceFirst("^/a/[a-f0-9]{32}/", "/");
            if (!(path.matches("/api/spaces/[^/]+/(?:git/[^/]+/download|file_download)")
                    || (path.equals("/api/direct") && uri.getQueryParameter("attachment") != null))) return;
            download = url;
            String name = uri.getQueryParameter("path");
            if (name != null) name = new java.io.File(name).getName();
            else name = URLUtil.guessFileName(url, disposition, mime);
            try {
                startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE).setType("application/octet-stream")
                    .putExtra(Intent.EXTRA_TITLE, name), SAVE);
            } catch (ActivityNotFoundException e) { download = null; }
        });
        view.setWebChromeClient(new WebChromeClient() {
            @Override public void onPermissionRequest(PermissionRequest req) {
                if (view != browser || pendingCamera != null || !localVideo(req)) { req.deny(); return; }
                if (checkSelfPermission(android.Manifest.permission.CAMERA)
                        == android.content.pm.PackageManager.PERMISSION_GRANTED) {
                    req.grant(new String[]{PermissionRequest.RESOURCE_VIDEO_CAPTURE});
                } else {
                    pendingCamera = req;
                    requestPermissions(new String[]{android.Manifest.permission.CAMERA}, CAMERA);
                }
            }
            @Override public void onPermissionRequestCanceled(PermissionRequest req) {
                if (req == pendingCamera) pendingCamera = null;
            }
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
        cookies.setCookie(root, "encollab_android=" + ClientService.SECRET + "; Path=/; HttpOnly; SameSite=Lax",
            ok -> {
                if (browser != view) return;
                if (ok) view.loadUrl(root + target);
                else message("Could not establish a private local session.");
            });
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == SAVE) {
            String url = download;
            download = null;
            Uri dest = data == null ? null : data.getData();
            if (result == RESULT_OK && url != null && isApiDownload(url)
                    && dest != null && "content".equals(dest.getScheme())) {
                String cookie = CookieManager.getInstance().getCookie(url);
                new Thread(() -> saveFile(url, cookie, dest)).start();
            }
            return;
        }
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

    private void saveFile(String url, String cookie, Uri dest) {
        java.net.HttpURLConnection conn = null;
        try {
            conn = (java.net.HttpURLConnection) new java.net.URL(url).openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("Cookie", cookie);
            if (conn.getResponseCode() != 200) throw new java.io.IOException();
            try (java.io.InputStream in = conn.getInputStream();
                 java.io.OutputStream out = getContentResolver().openOutputStream(dest, "wt")) {
                byte[] buf = new byte[32768];
                int n;
                while ((n = in.read(buf)) != -1) out.write(buf, 0, n);
            }
        } catch (Exception error) {
            runOnUiThread(() -> android.widget.Toast.makeText(this, "Could not save file", 1).show());
        } finally {
            if (conn != null) conn.disconnect();
        }
    }

    @Override public void onBackPressed() {
        if (browser != null && browser.canGoBack()) browser.goBack();
        else super.onBackPressed();
    }

    @Override protected void onDestroy() {
        if (pendingCamera != null) { pendingCamera.deny(); pendingCamera = null; }
        if (pending != null) pending.onReceiveValue(null);
        if (browser != null) {
            if (browser.getParent() instanceof android.view.ViewGroup parent) parent.removeView(browser);
            browser.destroy();
            browser = null;
        }
        super.onDestroy();
    }
}
