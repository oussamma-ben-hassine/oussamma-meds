package tn.oussamma.meds;

import android.app.NotificationManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;

import org.json.JSONObject;

import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;

public class MedsActionReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (!"ACTION_TAKEN".equals(intent.getAction())) return;

        int notifId = intent.getIntExtra("notif_id", 0);
        long medId = intent.getLongExtra("medication_id", 0);
        String date = intent.getStringExtra("scheduled_date");
        String time = intent.getStringExtra("scheduled_time");

        NotificationManager nm = (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null && notifId != 0) {
            nm.cancel(notifId);
        }

        if (medId <= 0 || date == null || time == null) return;

        SharedPreferences prefs = context.getSharedPreferences(MedsPushService.PREFS_NAME, Context.MODE_PRIVATE);
        String token = prefs.getString(MedsPushService.KEY_TOKEN, "");
        String apiBase = prefs.getString(MedsPushService.KEY_API_BASE, "https://meds.oussamma.tn");
        if (token.isEmpty()) return;

        PendingResult pendingResult = goAsync();
        new Thread(() -> {
            HttpURLConnection conn = null;
            try {
                URL url = new URL(apiBase + "/api/doses/confirm");
                conn = (HttpURLConnection) url.openConnection();
                conn.setRequestMethod("POST");
                conn.setDoOutput(true);
                conn.setConnectTimeout(8000);
                conn.setReadTimeout(8000);
                conn.setRequestProperty("Authorization", "Bearer " + token);
                conn.setRequestProperty("Content-Type", "application/json");

                JSONObject body = new JSONObject();
                body.put("medication_id", medId);
                body.put("scheduled_date", date);
                body.put("scheduled_time", time);
                body.put("status", "taken");

                try (OutputStream os = conn.getOutputStream()) {
                    os.write(body.toString().getBytes(StandardCharsets.UTF_8));
                }
                conn.getResponseCode();
            } catch (Exception ignored) {
            } finally {
                if (conn != null) conn.disconnect();
                pendingResult.finish();
            }
        }).start();
    }
}
