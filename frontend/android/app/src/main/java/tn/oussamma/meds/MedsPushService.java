package tn.oussamma.meds;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.AudioAttributes;
import android.media.RingtoneManager;
import android.net.Uri;
import android.os.Build;
import android.os.IBinder;
import android.os.SystemClock;

import androidx.core.app.NotificationCompat;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;

public class MedsPushService extends Service {
    public static final String PREFS_NAME = "oussamma_meds_push_prefs";
    public static final String KEY_TOKEN = "jwt_token";
    public static final String KEY_API_BASE = "api_base";
    public static final String KEY_SEEN_KEYS = "seen_notif_keys";

    private static final String CHANNEL_BG = "meds_bg_service_v1";
    private static final String CHANNEL_ALERTS = "meds_push_alerts_v1";
    private static final int FG_NOTIFICATION_ID = 9001;

    private ScheduledExecutorService scheduler;
    public static volatile boolean isRunning = false;

    @Override
    public void onCreate() {
        super.onCreate();
        createChannels();
        isRunning = true;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        Notification fg = buildForegroundNotification();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(FG_NOTIFICATION_ID, fg, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        } else {
            startForeground(FG_NOTIFICATION_ID, fg);
        }

        if (scheduler == null || scheduler.isShutdown()) {
            scheduler = Executors.newSingleThreadScheduledExecutor();
            scheduler.scheduleWithFixedDelay(this::pollNotifications, 2, 25, TimeUnit.SECONDS);
        }
        return START_STICKY;
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        // Auto-restart service if user swipes the app from recents
        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        String token = prefs.getString(KEY_TOKEN, "");
        if (!token.isEmpty()) {
            Intent restartIntent = new Intent(getApplicationContext(), MedsPushService.class);
            PendingIntent pi = PendingIntent.getService(
                getApplicationContext(),
                1001,
                restartIntent,
                PendingIntent.FLAG_ONE_SHOT | PendingIntent.FLAG_IMMUTABLE
            );
            AlarmManager am = (AlarmManager) getSystemService(Context.ALARM_SERVICE);
            if (am != null) {
                am.set(AlarmManager.ELAPSED_REALTIME, SystemClock.elapsedRealtime() + 3000, pi);
            }
        }
        super.onTaskRemoved(rootIntent);
    }

    @Override
    public void onDestroy() {
        isRunning = false;
        if (scheduler != null) {
            scheduler.shutdownNow();
            scheduler = null;
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void createChannels() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (nm == null) return;

        NotificationChannel bg = new NotificationChannel(
            CHANNEL_BG,
            "Service de suivi en arrière-plan",
            NotificationManager.IMPORTANCE_MIN
        );
        bg.setShowBadge(false);
        bg.setSound(null, null);
        nm.createNotificationChannel(bg);

        Uri soundUri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION);
        AudioAttributes attrs = new AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ALARM)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build();

        NotificationChannel alerts = new NotificationChannel(
            CHANNEL_ALERTS,
            "Rappels Médicaments & Alertes Push",
            NotificationManager.IMPORTANCE_HIGH
        );
        alerts.setDescription("Notifications push instantanées pour les prises et retards");
        alerts.enableVibration(true);
        alerts.setVibrationPattern(new long[]{0, 400, 200, 400, 200, 600});
        alerts.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
        alerts.setSound(soundUri, attrs);
        nm.createNotificationChannel(alerts);
    }

    private Notification buildForegroundNotification() {
        Intent openIntent = new Intent(this, MainActivity.class);
        PendingIntent pi = PendingIntent.getActivity(
            this,
            0,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );
        return new NotificationCompat.Builder(this, CHANNEL_BG)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle("Oussamma Meds actif")
            .setContentText("Rappels médicaments & alertes famille connectés")
            .setOngoing(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setContentIntent(pi)
            .build();
    }

    private void pollNotifications() {
        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        String token = prefs.getString(KEY_TOKEN, "");
        String apiBase = prefs.getString(KEY_API_BASE, "https://meds.oussamma.tn");
        if (token.isEmpty()) return;

        HttpURLConnection conn = null;
        try {
            URL url = new URL(apiBase + "/api/push/pending-notifications");
            conn = (HttpURLConnection) url.openConnection();
            conn.setRequestMethod("GET");
            conn.setConnectTimeout(8000);
            conn.setReadTimeout(8000);
            conn.setRequestProperty("Authorization", "Bearer " + token);

            int code = conn.getResponseCode();
            if (code != 200) return;

            BufferedReader br = new BufferedReader(new InputStreamReader(conn.getInputStream()));
            StringBuilder sb = new StringBuilder();
            String line;
            while ((line = br.readLine()) != null) sb.append(line);
            br.close();

            JSONObject root = new JSONObject(sb.toString());
            JSONArray arr = root.optJSONArray("notifications");
            if (arr == null || arr.length() == 0) return;

            Set<String> seen = new HashSet<>(prefs.getStringSet(KEY_SEEN_KEYS, new HashSet<>()));
            boolean changed = false;

            for (int i = 0; i < arr.length(); i++) {
                JSONObject item = arr.getJSONObject(i);
                String key = item.optString("notif_key", "");
                if (key.isEmpty() || seen.contains(key)) continue;

                showPushNotification(item);
                seen.add(key);
                changed = true;
            }

            if (changed) {
                if (seen.size() > 250) {
                    Set<String> trimmed = new HashSet<>();
                    int count = 0;
                    for (String k : seen) {
                        if (count++ >= 100) trimmed.add(k);
                    }
                    seen = trimmed;
                }
                prefs.edit().putStringSet(KEY_SEEN_KEYS, seen).apply();
            }
        } catch (Exception ignored) {
        } finally {
            if (conn != null) conn.disconnect();
        }
    }

    private Bitmap downloadBitmap(String apiBase, String photoUrl) {
        if (photoUrl == null || photoUrl.isEmpty()) return null;
        HttpURLConnection conn = null;
        try {
            String full = photoUrl.startsWith("http") ? photoUrl : apiBase + photoUrl;
            conn = (HttpURLConnection) new URL(full).openConnection();
            conn.setConnectTimeout(5000);
            conn.setReadTimeout(5000);
            if (conn.getResponseCode() == 200) {
                return BitmapFactory.decodeStream(conn.getInputStream());
            }
        } catch (Exception ignored) {
        } finally {
            if (conn != null) conn.disconnect();
        }
        return null;
    }

    private void showPushNotification(JSONObject item) {
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (nm == null) return;

        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        String apiBase = prefs.getString(KEY_API_BASE, "https://meds.oussamma.tn");

        int notifId = item.optInt("notif_id", (int) (System.currentTimeMillis() % 100000));
        String kind = item.optString("kind", "dose_due");
        String title = item.optString("title", "Oussamma Meds");
        String body = item.optString("body", "");
        long medId = item.optLong("medication_id", 0);
        String schedDate = item.optString("scheduled_date", "");
        String schedTime = item.optString("scheduled_time", "");
        String phone = item.optString("phone", "");
        String photoUrl = item.optString("photo_url", "");
        Bitmap medPhoto = downloadBitmap(apiBase, photoUrl);

        Intent openIntent = new Intent(this, MainActivity.class);
        openIntent.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent openPi = PendingIntent.getActivity(
            this,
            notifId,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );

        NotificationCompat.Builder builder = new NotificationCompat.Builder(this, CHANNEL_ALERTS)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(title)
            .setContentText(body)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setCategory(NotificationCompat.CATEGORY_ALARM)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setAutoCancel(true)
            .setVibrate(new long[]{0, 400, 200, 400, 200, 600})
            .setSound(RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION))
            .setContentIntent(openPi);

        if (medPhoto != null) {
            builder.setLargeIcon(medPhoto)
                .setStyle(new NotificationCompat.BigPictureStyle()
                    .bigPicture(medPhoto)
                    .setSummaryText(body));
        } else {
            builder.setStyle(new NotificationCompat.BigTextStyle().bigText(body));
        }

        if ("dose_due".equals(kind) && medId > 0) {
            Intent takenIntent = new Intent(this, MedsActionReceiver.class);
            takenIntent.setAction("ACTION_TAKEN");
            takenIntent.putExtra("notif_id", notifId);
            takenIntent.putExtra("medication_id", medId);
            takenIntent.putExtra("scheduled_date", schedDate);
            takenIntent.putExtra("scheduled_time", schedTime);
            PendingIntent takenPi = PendingIntent.getBroadcast(
                this,
                notifId + 1,
                takenIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
            );
            builder.addAction(0, "✅ J'ai pris", takenPi);
        }

        if ("late_alert".equals(kind) && !phone.isEmpty()) {
            Intent callIntent = new Intent(Intent.ACTION_DIAL, Uri.parse("tel:" + phone));
            PendingIntent callPi = PendingIntent.getActivity(
                this,
                notifId + 2,
                callIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
            );
            builder.addAction(0, "📞 Appeler", callPi);
        }

        nm.notify(notifId, builder.build());
    }
}
