import { App as CapApp } from '@capacitor/app';
import { Browser } from '@capacitor/browser';
import { registerPlugin } from '@capacitor/core';
import { LocalNotifications } from '@capacitor/local-notifications';
import { TextToSpeech } from '@capacitor-community/text-to-speech';
import { apiFetch, DEFAULT_PROD_URL, getApiBase, getToken, isNativeApp } from './api';
import { Lang, LateAlertView, UpcomingAlarmItem } from './types';

interface MedsPushPluginInterface {
  startService(options: { token: string; apiBase: string }): Promise<{ started: boolean }>;
  stopService(): Promise<void>;
  getServiceStatus(): Promise<{ running: boolean; ignoringBatteryOptimizations: boolean }>;
  requestIgnoreBatteryOptimizations(): Promise<void>;
}

const MedsPush = registerPlugin<MedsPushPluginInterface>('MedsPush');

export async function startAutonomousPushService(): Promise<void> {
  if (!isNativeApp()) return;
  const token = getToken();
  if (!token) return;
  try {
    await MedsPush.startService({
      token,
      apiBase: getApiBase() || DEFAULT_PROD_URL,
    });
  } catch {
    // ignore
  }
}

export async function stopAutonomousPushService(): Promise<void> {
  if (!isNativeApp()) return;
  try {
    await MedsPush.stopService();
  } catch {
    // ignore
  }
}

export async function getAutonomousPushStatus(): Promise<{
  running: boolean;
  ignoringBatteryOptimizations: boolean;
}> {
  if (!isNativeApp()) {
    return { running: false, ignoringBatteryOptimizations: true };
  }
  try {
    return await MedsPush.getServiceStatus();
  } catch {
    return { running: false, ignoringBatteryOptimizations: true };
  }
}

export async function requestUnrestrictedBattery(): Promise<void> {
  if (!isNativeApp()) return;
  try {
    await MedsPush.requestIgnoreBatteryOptimizations();
  } catch {
    // ignore
  }
}

const ALARM_CHANNEL_ID = 'meds_alarm_v1';
const CAREGIVER_CHANNEL_ID = 'meds_caregiver_alert_v1';

/** Play a pleasant, clearly audible chime via Web Audio API */
export function playChime(urgent = false): void {
  try {
    const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const notes = urgent ? [880, 660, 880, 987] : [523.25, 659.25, 783.99];
    notes.forEach((freq, idx) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = urgent ? 'triangle' : 'sine';
      osc.frequency.value = freq;
      gain.gain.setValueAtTime(0.001, ctx.currentTime + idx * 0.22);
      gain.gain.exponentialRampToValueAtTime(0.25, ctx.currentTime + idx * 0.22 + 0.03);
      gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + idx * 0.22 + 0.2);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(ctx.currentTime + idx * 0.22);
      osc.stop(ctx.currentTime + idx * 0.22 + 0.22);
    });
  } catch {
    // ignore audio block
  }
}

/** Speak reminder text aloud in French or Arabic (Native Android TTS or Web Speech API) */
export async function speakText(text: string, lang: Lang): Promise<void> {
  const bcp47 = lang === 'ar' ? 'ar-TN' : 'fr-FR';
  if (isNativeApp()) {
    try {
      await TextToSpeech.stop().catch(() => {});
      await TextToSpeech.speak({
        text,
        lang: bcp47,
        rate: 0.92,
        pitch: 1.0,
        volume: 1.0,
      });
      return;
    } catch {
      // fallback to web speechSynthesis
    }
  }
  try {
    if ('speechSynthesis' in window) {
      window.speechSynthesis.cancel();
      const utter = new SpeechSynthesisUtterance(text);
      utter.lang = bcp47;
      utter.rate = 0.92;
      window.speechSynthesis.speak(utter);
    }
  } catch {
    // ignore
  }
}

/** Open OIDC SSO login on Web or via Chrome Custom Tabs + Deep Link on Android APK */
export async function startSsoLogin(slug: string): Promise<void> {
  const base = getApiBase();
  if (isNativeApp()) {
    const url = `${base}/api/auth/sso/${encodeURIComponent(slug)}/start?platform=android`;
    await Browser.open({ url });
  } else {
    window.location.href = `/api/auth/sso/${encodeURIComponent(slug)}/start?platform=web`;
  }
}

/** Listen for Android deep link callback tn.oussamma.meds://auth#sso_token=... */
export function registerDeepLinkAuthListener(onToken: (jwt: string) => void): () => void {
  if (!isNativeApp()) return () => {};
  let removeFn: (() => void) | null = null;
  CapApp.addListener('appUrlOpen', (event) => {
    const url = event.url || '';
    const match = url.match(/sso_token=([^&#]+)/);
    if (match && match[1]) {
      const jwt = decodeURIComponent(match[1]);
      Browser.close().catch(() => {});
      onToken(jwt);
    }
  }).then((handle) => {
    removeFn = () => handle.remove();
  });
  return () => {
    if (removeFn) removeFn();
  };
}

let channelsReadyPromise: Promise<boolean> | null = null;

async function ensureChannelsAndPermissions(
  onQuickTaken?: (medId: number, date: string, time: string) => void,
): Promise<boolean> {
  if (!isNativeApp()) return false;
  try {
    const perm = await LocalNotifications.checkPermissions();
    if (perm.display !== 'granted') {
      const req = await LocalNotifications.requestPermissions();
      if (req.display !== 'granted') return false;
    }

    await LocalNotifications.createChannel({
      id: ALARM_CHANNEL_ID,
      name: 'Rappels Médicaments (Alarmes Exactes)',
      description: 'Alertes prioritaires avec sonnerie et vibration à l’heure exacte des médicaments',
      importance: 5,
      visibility: 1,
      vibration: true,
      lights: true,
    }).catch(() => {});

    await LocalNotifications.createChannel({
      id: CAREGIVER_CHANNEL_ID,
      name: 'Alertes Retard Proches',
      description: 'Alertes urgentes lorsqu’un proche suivi est en retard sur un médicament',
      importance: 5,
      visibility: 1,
      vibration: true,
      lights: true,
    }).catch(() => {});

    await LocalNotifications.registerActionTypes({
      types: [
        {
          id: 'MED_REMINDER_ACTIONS',
          actions: [
            { id: 'taken', title: '✅ J’ai pris' },
            { id: 'snooze', title: '⏰ +5 min' },
          ],
        },
      ],
    }).catch(() => {});

    if (onQuickTaken) {
      await LocalNotifications.removeAllListeners().catch(() => {});
      await LocalNotifications.addListener('localNotificationActionPerformed', (evt) => {
        const extra = evt.notification.extra || {};
        if (evt.actionId === 'taken' && extra.medication_id && extra.scheduled_date && extra.scheduled_time) {
          onQuickTaken(Number(extra.medication_id), String(extra.scheduled_date), String(extra.scheduled_time));
        } else if (evt.actionId === 'snooze' && extra.medication_name) {
          const snoozeAt = new Date(Date.now() + 5 * 60 * 1000);
          LocalNotifications.schedule({
            notifications: [
              {
                id: Math.floor(Math.random() * 900000) + 100000,
                title: `⏰ Rappel : ${extra.medication_name}`,
                body: `${extra.dosage_label || ''} — Appuyez après avoir pris la dose.`,
                channelId: ALARM_CHANNEL_ID,
                actionTypeId: 'MED_REMINDER_ACTIONS',
                schedule: { at: snoozeAt, allowWhileIdle: true },
                extra,
              },
            ],
          }).catch(() => {});
        }
      });
    }

    return true;
  } catch {
    return false;
  }
}

/** Initialize Android notification channels & action buttons */
export async function initNativeNotifications(
  onQuickTaken: (medId: number, date: string, time: string) => void,
): Promise<boolean> {
  if (!isNativeApp()) return false;
  channelsReadyPromise = ensureChannelsAndPermissions(onQuickTaken);
  return channelsReadyPromise;
}

export interface NativeAlarmStatus {
  notificationsGranted: boolean;
  exactAlarmGranted: boolean;
  pendingCount: number;
}

export async function getNativeAlarmStatus(): Promise<NativeAlarmStatus> {
  if (!isNativeApp()) {
    return { notificationsGranted: false, exactAlarmGranted: false, pendingCount: 0 };
  }
  try {
    const perm = await LocalNotifications.checkPermissions();
    let exactGranted = true;
    try {
      const exact = await LocalNotifications.checkExactNotificationSetting();
      exactGranted = exact.exact_alarm === 'granted';
    } catch {
      exactGranted = true;
    }
    const pending = await LocalNotifications.getPending().catch(() => ({ notifications: [] }));
    return {
      notificationsGranted: perm.display === 'granted',
      exactAlarmGranted: exactGranted,
      pendingCount: pending.notifications.length,
    };
  } catch {
    return { notificationsGranted: false, exactAlarmGranted: false, pendingCount: 0 };
  }
}

export async function openExactAlarmSettings(): Promise<boolean> {
  if (!isNativeApp()) return false;
  try {
    const res = await LocalNotifications.changeExactNotificationSetting();
    return res.exact_alarm === 'granted';
  } catch {
    return false;
  }
}

export async function scheduleTestAlarm5s(lang: Lang): Promise<boolean> {
  if (!isNativeApp()) return false;
  try {
    const ok = await (channelsReadyPromise || ensureChannelsAndPermissions());
    if (!ok) return false;
    await LocalNotifications.schedule({
      notifications: [
        {
          id: 999991,
          title:
            lang === 'ar'
              ? '💊 تجربة تنبيه أدويتي'
              : '💊 Test alarme Oussamma Meds',
          body:
            lang === 'ar'
              ? 'التنبيهات الدقيقة تعمل بنجاح حتى والهاتف مقفل!'
              : 'Les alarmes exactes fonctionnent même écran verrouillé !',
          channelId: ALARM_CHANNEL_ID,
          actionTypeId: 'MED_REMINDER_ACTIONS',
          schedule: {
            at: new Date(Date.now() + 5000),
            allowWhileIdle: true,
          },
        },
      ],
    });
    return true;
  } catch {
    return false;
  }
}

export function registerAppResumeListener(onResume: () => void): () => void {
  if (!isNativeApp()) return () => {};
  let removeFn: (() => void) | null = null;
  CapApp.addListener('appStateChange', (state) => {
    if (state.isActive) {
      onResume();
    }
  }).then((handle) => {
    removeFn = () => handle.remove();
  });
  return () => {
    if (removeFn) removeFn();
  };
}

/** Sync the next 7 days of exact medication alarms onto Android LocalNotifications */
export async function syncNativeAlarms(patientId: number, lang: Lang): Promise<number> {
  if (!isNativeApp()) return 0;
  try {
    const ok = await (channelsReadyPromise || ensureChannelsAndPermissions());
    if (!ok) return 0;

    const upcoming = await apiFetch<UpcomingAlarmItem[]>(
      `/api/patients/${patientId}/upcoming-alarms`,
    );

    // Clear previously scheduled medication notifications before rescheduling
    const pending = await LocalNotifications.getPending();
    if (pending.notifications.length > 0) {
      await LocalNotifications.cancel({
        notifications: pending.notifications.map((n) => ({ id: n.id })),
      });
    }

    if (upcoming.length === 0) return 0;

    await LocalNotifications.schedule({
      notifications: upcoming.map((item) => ({
        id: item.notification_id,
        title:
          lang === 'ar'
            ? `💊 حان وقت الدواء (${item.scheduled_time}) — ${item.medication_name}`
            : `💊 Médicament ${item.scheduled_time} — ${item.medication_name}`,
        body:
          lang === 'ar'
            ? `${item.dosage_label}${item.instructions ? ' · ' + item.instructions : ''}`
            : `${item.dosage_label}${item.instructions ? ' · ' + item.instructions : ''}`,
        channelId: ALARM_CHANNEL_ID,
        actionTypeId: 'MED_REMINDER_ACTIONS',
        schedule: {
          at: new Date(item.fire_at_ms),
          allowWhileIdle: true,
        },
        extra: {
          medication_id: item.medication_id,
          medication_name: item.medication_name,
          dosage_label: item.dosage_label,
          scheduled_date: item.scheduled_date,
          scheduled_time: item.scheduled_time,
        },
      })),
    });

    const after = await LocalNotifications.getPending().catch(() => ({ notifications: [] }));
    return after.notifications.length || upcoming.length;
  } catch {
    return 0;
  }
}

/** Fire an immediate local notification on Android or Browser for a caregiver late alert */
export async function fireCaregiverLateNotification(alert: LateAlertView): Promise<void> {
  playChime(true);
  const title = `⚠️ Retard — ${alert.patient_name}`;
  const body = `${alert.medication_name} (${alert.dosage_label}) prévu à ${alert.scheduled_time} (+${alert.delay_minutes} min). Appelez-le !`;

  if (isNativeApp()) {
    try {
      await LocalNotifications.schedule({
        notifications: [
          {
            id: 700000 + (alert.id % 200000),
            title,
            body,
            channelId: CAREGIVER_CHANNEL_ID,
            schedule: { at: new Date(Date.now() + 500), allowWhileIdle: true },
            extra: { alert_id: alert.id, patient_id: alert.patient_id },
          },
        ],
      });
    } catch {
      // ignore
    }
    return;
  }

  if ('Notification' in window && Notification.permission === 'granted') {
    try {
      new Notification(title, {
        body,
        icon: '/icon.svg',
        tag: `meds-late-${alert.id}`,
        requireInteraction: true,
      });
    } catch {
      // ignore
    }
  }
}

/** Register Service Worker & subscribe browser to VAPID Web Push */
function urlBase64ToUint8Array(base64String: string): Uint8Array {
  const padding = '='.repeat((4 - (base64String.length % 4)) % 4);
  const base64 = (base64String + padding).replace(/-/g, '+').replace(/_/g, '/');
  const rawData = window.atob(base64);
  const outputArray = new Uint8Array(rawData.length);
  for (let i = 0; i < rawData.length; ++i) {
    outputArray[i] = rawData.charCodeAt(i);
  }
  return outputArray;
}

export async function subscribeWebPush(): Promise<{ ok: boolean; message: string }> {
  if (isNativeApp()) {
    const perm = await LocalNotifications.requestPermissions();
    return {
      ok: perm.display === 'granted',
      message:
        perm.display === 'granted'
          ? 'Notifications natives Android activées !'
          : 'Autorisation refusée sur Android.',
    };
  }
  if (!('serviceWorker' in navigator) || !('PushManager' in window)) {
    return { ok: false, message: 'Web Push non supporté par ce navigateur.' };
  }
  const perm = await Notification.requestPermission();
  if (perm !== 'granted') {
    return { ok: false, message: 'Permission de notification refusée.' };
  }
  const reg = await navigator.serviceWorker.register('/sw.js');
  await navigator.serviceWorker.ready;
  const { public_key } = await apiFetch<{ public_key: string }>('/api/push/vapid-public-key');
  const existing = await reg.pushManager.getSubscription();
  const sub =
    existing ||
    (await reg.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: urlBase64ToUint8Array(public_key) as BufferSource,
    }));
  const json = sub.toJSON();
  await apiFetch('/api/push/subscribe', {
    method: 'POST',
    body: JSON.stringify({
      endpoint: json.endpoint,
      keys: {
        p256dh: json.keys?.p256dh || '',
        auth: json.keys?.auth || '',
      },
      user_agent: navigator.userAgent,
    }),
  });
  return { ok: true, message: 'Notifications Web Push activées sur cet appareil !' };
}
