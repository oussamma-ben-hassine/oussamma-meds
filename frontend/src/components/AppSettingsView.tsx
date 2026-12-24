import React, { useEffect, useState } from 'react';
import {
  BellRing,
  Download,
  RefreshCw,
  Save,
  Smartphone,
  Sparkles,
  User as UserIcon,
  Volume2,
} from 'lucide-react';
import { apiFetch, getApiBase, isNativeApp } from '../api';
import { t } from '../i18n';
import {
  getAutonomousPushStatus,
  openExactAlarmSettings,
  playChime,
  requestUnrestrictedBattery,
  scheduleTestAlarm5s,
  speakText,
  subscribeWebPush,
  syncNativeAlarms,
} from '../native';
import { BootstrapResponse, Lang, User } from '../types';

interface Props {
  user: User;
  bootstrap: BootstrapResponse | null;
  lang: Lang;
  scheduledAlarmsCount: number;
  onUserUpdated: (u: User) => void;
  onAlarmsSynced: (count: number) => void;
  onToast: (msg: string) => void;
}

interface ApkInfo {
  available: boolean;
  version: string;
  filename: string;
  size_bytes?: number;
  sha256?: string;
  download_url: string;
}

export const AppSettingsView: React.FC<Props> = ({
  user,
  bootstrap,
  lang,
  scheduledAlarmsCount,
  onUserUpdated,
  onAlarmsSynced,
  onToast,
}) => {
  const [displayName, setDisplayName] = useState(user.display_name);
  const [phone, setPhone] = useState(user.phone);
  const [language, setLanguage] = useState<Lang>(user.language);
  const [timezone, setTimezone] = useState(user.timezone);
  const [seniorMode, setSeniorMode] = useState(user.senior_mode);
  const [voiceEnabled, setVoiceEnabled] = useState(user.voice_enabled);
  const [grace, setGrace] = useState(user.default_grace_minutes);
  const [saving, setSaving] = useState(false);
  const [apkInfo, setApkInfo] = useState<ApkInfo | null>(null);
  const [pushStatus, setPushStatus] = useState<string>('');

  useEffect(() => {
    apiFetch<ApkInfo>('/api/download/apk-info')
      .then(setApkInfo)
      .catch(() => {});
  }, []);

  const handleSaveProfile = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      const updated = await apiFetch<User>('/api/auth/me', {
        method: 'PUT',
        body: JSON.stringify({
          display_name: displayName,
          phone,
          language,
          timezone,
          senior_mode: seniorMode,
          voice_enabled: voiceEnabled,
          default_grace_minutes: grace,
        }),
      });
      onUserUpdated(updated);
      onToast(lang === 'ar' ? 'تم حفظ الإعدادات' : 'Profil et préférences enregistrés !');
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setSaving(false);
    }
  };

  const handleEnableNotifications = async () => {
    try {
      const res = await subscribeWebPush();
      setPushStatus(res.message);
      onToast(res.message);
      if (isNativeApp()) {
        const count = await syncNativeAlarms(user.id, language);
        onAlarmsSynced(count);
      }
    } catch (err: any) {
      onToast(err.message);
    }
  };

  const handleTestNotif = async () => {
    playChime(false);
    speakText(
      language === 'ar'
        ? 'تجربة التنبيه الصوتي لتطبيق أدويتي. الصوت يعمل بشكل ممتاز.'
        : 'Test du rappel vocal Oussamma Meds. Les alertes fonctionnent parfaitement.',
      language,
    );
    try {
      await apiFetch('/api/push/test', { method: 'POST' });
      onToast('Notification test envoyée !');
    } catch {
      onToast('Son et voix testés localement !');
    }
  };

  const handleResyncAndroid = async () => {
    const count = await syncNativeAlarms(user.id, language);
    onAlarmsSynced(count);
    onToast(`${count} ${t(lang, 'alarmsScheduled')}`);
  };

  const apkDownloadHref = `${getApiBase()}/api/download/apk`;
  const apkSizeMb = apkInfo?.size_bytes
    ? `${(apkInfo.size_bytes / (1024 * 1024)).toFixed(1)} Mo`
    : '';

  return (
    <div className="grid-2">
      {/* Left: Android APK & Notifications */}
      <div>
        <div className="card" style={{ marginBottom: 16 }}>
          <h2 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 10 }}>
            <Smartphone size={24} color="var(--accent)" />
            {t(lang, 'apkTitle')}
          </h2>
          <p style={{ color: 'var(--text-secondary)', marginTop: 0 }}>
            {t(lang, 'apkSubtitle')}
          </p>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
            <button className="btn btn-primary" onClick={handleEnableNotifications}>
              <BellRing size={20} />
              {t(lang, 'enableWebPush')}
            </button>

            <button className="btn" onClick={handleTestNotif}>
              <Volume2 size={18} />
              {t(lang, 'testNotification')}
            </button>

            {isNativeApp() && (
              <>
                <button className="btn btn-soft" onClick={handleResyncAndroid}>
                  <RefreshCw size={18} />
                  {t(lang, 'syncAlarms')} ({scheduledAlarmsCount})
                </button>
                <button
                  className="btn btn-primary"
                  onClick={async () => {
                    const ok = await scheduleTestAlarm5s(lang);
                    onToast(
                      ok
                        ? '⏰ Alarme test programmée dans 5 secondes (verrouillez l’écran pour tester) !'
                        : 'Autorisez d’abord les notifications.',
                    );
                  }}
                >
                  <BellRing size={18} />
                  Tester alarme Android dans 5 sec
                </button>
                <button
                  className="btn"
                  onClick={() => openExactAlarmSettings()}
                >
                  ⚙️ Réglage Android « Alarmes exactes »
                </button>
                <button
                  className="btn"
                  onClick={async () => {
                    await requestUnrestrictedBattery();
                    const st = await getAutonomousPushStatus();
                    onToast(
                      st.ignoringBatteryOptimizations
                        ? '✅ Service Push autonome sans restriction batterie !'
                        : 'Autorisez « Aucune restriction » pour garder les notifications 24h/24.',
                    );
                  }}
                >
                  🔋 Autoriser en arrière-plan (sans restriction batterie)
                </button>
              </>
            )}

            {pushStatus && (
              <div className="badge badge-success" style={{ alignSelf: 'flex-start' }}>
                {pushStatus}
              </div>
            )}
          </div>

          <hr style={{ border: 'none', borderTop: '1px solid var(--border-subtle)', margin: '18px 0' }} />

          {apkInfo?.available ? (
            <div>
              <a
                href={apkDownloadHref}
                download="oussamma-meds.apk"
                className="btn btn-success"
                style={{ width: '100%', padding: '14px 18px', fontSize: '1.05rem' }}
              >
                <Download size={22} />
                {t(lang, 'downloadApk')} {apkSizeMb ? `(${apkSizeMb})` : ''}
              </a>
              <div style={{ marginTop: 10, fontSize: '0.84rem', color: 'var(--text-muted)' }}>
                Version {apkInfo.version} · Package <code>tn.oussamma.meds</code>
                <ol style={{ paddingInlineStart: 20, marginTop: 8 }}>
                  <li>Téléchargez <strong>oussamma-meds.apk</strong> sur le téléphone Android.</li>
                  <li>Ouvrez le fichier et autorisez <em>« Sources inconnues »</em> si demandé.</li>
                  <li>Connectez-vous avec le SSO <code>oussamma.tn</code> et autorisez les notifications exactes.</li>
                </ol>
              </div>
            </div>
          ) : (
            <div className="badge badge-warning">
              APK Android en cours de publication sur le serveur.
            </div>
          )}
        </div>

        {/* AI V2 Status Card */}
        <div className="card">
          <h3 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 8 }}>
            <Sparkles size={20} color="var(--accent)" />
            {t(lang, 'aiV2Title')}
          </h3>
          <p style={{ fontSize: '0.9rem', color: 'var(--text-secondary)', marginTop: 0 }}>
            {t(lang, 'aiV2Desc')}
          </p>
          {bootstrap?.ai_ready ? (
            <span className="badge badge-success">
              ✓ IA SSO synchronisée : {bootstrap.ai_provider} ({bootstrap.ai_model})
            </span>
          ) : (
            <span className="badge badge-neutral">
              En attente de synchronisation SSO IA (configurable dans l’onglet Super-Admin)
            </span>
          )}
        </div>
      </div>

      {/* Right: Profile & Accessibility */}
      <div className="card">
        <h2 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 10 }}>
          <UserIcon size={24} color="var(--accent)" />
          {t(lang, 'profileTitle')}
        </h2>

        <form onSubmit={handleSaveProfile}>
          <div className="field">
            <label>{t(lang, 'displayName')}</label>
            <input
              className="input"
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
            />
          </div>

          <div className="field">
            <label>{t(lang, 'phoneLabel')}</label>
            <input
              className="input"
              type="tel"
              placeholder="+216 XX XXX XXX ou +33 6 XX XX XX XX"
              value={phone}
              onChange={(e) => setPhone(e.target.value)}
            />
          </div>

          <div className="grid-2">
            <div className="field">
              <label>{t(lang, 'languageLabel')}</label>
              <select value={language} onChange={(e) => setLanguage(e.target.value as Lang)}>
                <option value="fr">🇫🇷 Français</option>
                <option value="ar">🇹🇳 العربية (Arabe)</option>
              </select>
            </div>

            <div className="field">
              <label>{t(lang, 'timezoneLabel')}</label>
              <select value={timezone} onChange={(e) => setTimezone(e.target.value)}>
                <option value="Africa/Tunis">Africa/Tunis (Tunisie)</option>
                <option value="Europe/Paris">Europe/Paris (France)</option>
                <option value="Africa/Algiers">Africa/Algiers</option>
                <option value="Africa/Casablanca">Africa/Casablanca</option>
                <option value="UTC">UTC</option>
              </select>
            </div>
          </div>

          <div className="field">
            <label>{t(lang, 'graceMinutes')}</label>
            <select value={grace} onChange={(e) => setGrace(Number(e.target.value))}>
              <option value={5}>5 minutes</option>
              <option value={10}>10 minutes</option>
              <option value={15}>15 minutes</option>
              <option value={20}>20 minutes</option>
              <option value={30}>30 minutes</option>
            </select>
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 10, marginBottom: 18 }}>
            <label style={{ display: 'flex', alignItems: 'center', gap: 10, fontWeight: 700 }}>
              <input
                type="checkbox"
                checked={seniorMode}
                onChange={(e) => setSeniorMode(e.target.checked)}
              />
              {t(lang, 'seniorMode')} (texte agrandi, gros boutons haute visibilité)
            </label>
            <label style={{ display: 'flex', alignItems: 'center', gap: 10, fontWeight: 700 }}>
              <input
                type="checkbox"
                checked={voiceEnabled}
                onChange={(e) => setVoiceEnabled(e.target.checked)}
              />
              🔊 Lecture vocale automatique (FR / AR)
            </label>
          </div>

          <button className="btn btn-primary" type="submit" disabled={saving}>
            <Save size={18} />
            {saving ? '…' : t(lang, 'save')}
          </button>
        </form>
      </div>
    </div>
  );
};
