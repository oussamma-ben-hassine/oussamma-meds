package tn.oussamma.meds;

import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.Build;
import android.os.PowerManager;
import android.provider.Settings;

import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

@CapacitorPlugin(name = "MedsPush")
public class MedsPushPlugin extends Plugin {

    @PluginMethod
    public void startService(PluginCall call) {
        String token = call.getString("token", "");
        String apiBase = call.getString("apiBase", "https://meds.oussamma.tn");
        if (token == null || token.isEmpty()) {
            call.reject("Token required");
            return;
        }

        Context ctx = getContext();
        SharedPreferences prefs = ctx.getSharedPreferences(MedsPushService.PREFS_NAME, Context.MODE_PRIVATE);
        prefs.edit()
            .putString(MedsPushService.KEY_TOKEN, token)
            .putString(MedsPushService.KEY_API_BASE, apiBase)
            .apply();

        Intent svc = new Intent(ctx, MedsPushService.class);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            ctx.startForegroundService(svc);
        } else {
            ctx.startService(svc);
        }

        JSObject ret = new JSObject();
        ret.put("started", true);
        call.resolve(ret);
    }

    @PluginMethod
    public void stopService(PluginCall call) {
        Context ctx = getContext();
        SharedPreferences prefs = ctx.getSharedPreferences(MedsPushService.PREFS_NAME, Context.MODE_PRIVATE);
        prefs.edit().remove(MedsPushService.KEY_TOKEN).apply();
        ctx.stopService(new Intent(ctx, MedsPushService.class));
        call.resolve();
    }

    @PluginMethod
    public void getServiceStatus(PluginCall call) {
        Context ctx = getContext();
        boolean ignoringBattery = true;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PowerManager pm = (PowerManager) ctx.getSystemService(Context.POWER_SERVICE);
            if (pm != null) {
                ignoringBattery = pm.isIgnoringBatteryOptimizations(ctx.getPackageName());
            }
        }
        JSObject ret = new JSObject();
        ret.put("running", MedsPushService.isRunning);
        ret.put("ignoringBatteryOptimizations", ignoringBattery);
        call.resolve(ret);
    }

    @PluginMethod
    public void requestIgnoreBatteryOptimizations(PluginCall call) {
        Context ctx = getContext();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PowerManager pm = (PowerManager) ctx.getSystemService(Context.POWER_SERVICE);
            if (pm != null && !pm.isIgnoringBatteryOptimizations(ctx.getPackageName())) {
                Intent intent = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS);
                intent.setData(Uri.parse("package:" + ctx.getPackageName()));
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                ctx.startActivity(intent);
            }
        }
        call.resolve();
    }
}
