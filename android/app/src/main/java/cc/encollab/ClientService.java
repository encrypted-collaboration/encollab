package cc.encollab;

import android.app.*;
import android.content.*;
import android.net.*;
import android.os.*;
import java.security.SecureRandom;
import java.util.concurrent.Executors;

public final class ClientService extends Service {
    private static final String STATUS = "connection", ALERTS = "activity";
    private static final int LIVE = 1;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final java.util.concurrent.ExecutorService STARTUP = Executors.newSingleThreadExecutor();
    static final String SECRET = newSecret();
    private static int port; // STARTUP thread only
    private static ClientService current;
    private static boolean unlocked;
    private static final java.util.Set<String> accounts = new java.util.HashSet<>();
    private static native int startClient(String directory, String token);
    private static native void setActive(boolean active);

    private static String newSecret() {
        byte[] random = new byte[32];
        new SecureRandom().nextBytes(random);
        StringBuilder hex = new StringBuilder();
        for (byte b : random) hex.append(String.format(java.util.Locale.ROOT, "%02x", b & 255));
        return hex.toString();
    }

    final class Local extends Binder {
        ClientService service() { return ClientService.this; }
    }
    private final Local binder = new Local();
    private MainActivity screen;
    private boolean foreground, ready;
    private int bound;
    private NotificationManager manager;
    private final ConnectivityManager.NetworkCallback network = new ConnectivityManager.NetworkCallback() {
        private Network previous;
        @Override public void onAvailable(Network n) {
            if (previous != null && !n.equals(previous)) MAIN.post(() -> {
                if (current == ClientService.this && bound > 0) setActive(true);
            });
            previous = n;
        }
        @Override public void onLost(Network n) {
            MAIN.post(() -> {
                if (current == ClientService.this && bound > 0) setActive(true);
            });
        }
    };

    @Override public void onCreate() {
        super.onCreate();
        current = this;
        manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(STATUS, "Background connection",
            NotificationManager.IMPORTANCE_LOW));
        manager.createNotificationChannel(new NotificationChannel(ALERTS, "Messages and alerts",
            NotificationManager.IMPORTANCE_DEFAULT));
        getSystemService(ConnectivityManager.class).registerDefaultNetworkCallback(network);
        String directory = getNoBackupFilesDir().getAbsolutePath();
        STARTUP.execute(() -> {
            try {
                if (port == 0) {
                    System.loadLibrary("encollab_android");
                    port = startClient(directory, SECRET);
                }
            } catch (LinkageError ignored) { port = 0; }
            int result = port;
            MAIN.post(() -> {
                if (current != this) return;
                ready = true;
                bound = result;
                if (bound > 0) setActive(true);
                if (screen != null) screen.clientReady(bound);
            });
        });
    }

    @Override public IBinder onBind(Intent intent) { return binder; }

    void attach(MainActivity activity) {
        screen = activity;
        if (ready) {
            screen.clientReady(bound);
            if (bound > 0) setActive(true);
        }
        if (!manager.areNotificationsEnabled() && foreground) disable();
        if (unlocked && mode() == 2) enable();
    }

    void detach(MainActivity activity) {
        if (screen == activity) screen = null;
    }

    int mode() { return getSharedPreferences("notifications", MODE_PRIVATE).getInt("mode", 0); }
    void choose(int mode) {
        getSharedPreferences("notifications", MODE_PRIVATE).edit().putInt("mode", mode).apply();
        if (mode == 2 && unlocked) enable();
        else disable();
        if (mode == 0) manager.cancelAll();
    }

    private void enable() {
        if (foreground || screen == null || !manager.areNotificationsEnabled()) return;
        try {
            startForegroundService(new Intent(this, ClientService.class));
        } catch (IllegalStateException | SecurityException denied) {
            android.widget.Toast.makeText(this, "Background connection unavailable", 1).show();
        }
    }

    private void disable() {
        if (foreground) stopForeground(STOP_FOREGROUND_REMOVE);
        foreground = false;
        stopSelf();
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        boolean stop = intent != null && "stop".equals(intent.getAction());
        if (stop) {
            choose(1);
            return START_NOT_STICKY;
        }
        if (!unlocked || mode() != 2) {
            disable();
            return START_NOT_STICKY;
        }
        PendingIntent end = PendingIntent.getService(this, 0,
            new Intent(this, ClientService.class).setAction("stop"), PendingIntent.FLAG_IMMUTABLE);
        Notification status = notice(STATUS, "Background connection enabled", "")
            .setOngoing(true).setOnlyAlertOnce(true)
            .addAction(new Notification.Action.Builder((android.graphics.drawable.Icon)null,
                "Stop", end).build()).build();
        try {
            startForeground(LIVE, status);
            foreground = true;
        } catch (IllegalStateException | SecurityException denied) {
            disable();
            android.widget.Toast.makeText(this, "Background connection unavailable", 1).show();
        }
        return START_NOT_STICKY;
    }

    private Notification.Builder notice(String channel, String text, String route) {
        Intent intent = new Intent(this, MainActivity.class)
            .setFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .setAction(channel + ":" + java.util.UUID.randomUUID())
            .putExtra("route", route);
        PendingIntent open = PendingIntent.getActivity(this, 0,
            intent, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        return new Notification.Builder(this, channel).setContentTitle("Encollab")
            .setSmallIcon(android.R.drawable.stat_notify_chat).setContentText(text)
            .setVisibility(Notification.VISIBILITY_PRIVATE).setContentIntent(open);
    }

    // Called by JNI from Tokio workers. Never retain a WebView or Activity in Rust.
    private static void onClientEvent(String kind, String route) {
        MAIN.post(() -> {
            if ("unlocked".equals(kind)) accounts.add(route);
            if ("locked".equals(kind)) accounts.remove(route);
            unlocked = !accounts.isEmpty();
            if (current != null) current.deliver(kind, route);
        });
    }

    private void deliver(String kind, String route) {
        if ("locked".equals(kind)) {
            if (unlocked) {
                // Clear only notifications for the account that locked.
                for (android.service.notification.StatusBarNotification item : manager.getActiveNotifications()) {
                    if (item.getTag() != null && item.getTag().startsWith(route + ":"))
                        manager.cancel(item.getTag(), item.getId());
                }
                return;
            }
            disable();
            manager.cancelAll();
            return;
        }
        if ("unlocked".equals(kind)) {
            if (mode() == 2) enable();
            return;
        }
        if (!unlocked || (screen == null && !foreground) || mode() == 0 || !manager.areNotificationsEnabled()) return;
        if (!route.isEmpty() && screen != null && screen.reading(route)) return;
        String text = switch (kind) {
            case "chat_message" -> "New message";
            case "alert" -> "Security alert";
            case "inbox" -> "New inbox activity";
            case "calendar_reminder" -> "Calendar reminder";
            case "issue_due" -> "Issue due";
            case "team_revoked" -> "Team access revoked";
            default -> null;
        };
        if (text == null) return;
        try {
            String base = route.startsWith("/a/") ? route.substring(0, route.indexOf('/', 3)) : "";
            manager.notify(base + ":" + kind + route.hashCode(), 2, notice(ALERTS, text, route)
                .setAutoCancel(true).build());
        } catch (SecurityException ignored) { /* Permission changed while posting. */ }
    }

    @Override public void onDestroy() {
        current = null;
        screen = null;
        if (bound > 0) setActive(false);
        getSystemService(ConnectivityManager.class).unregisterNetworkCallback(network);
        super.onDestroy();
    }
}
