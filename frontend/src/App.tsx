import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  BellRing,
  CalendarCheck,
  Download,
  Eye,
  LogOut,
  Pill,
  Shield,
  Smartphone,
  Users,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import {
  apiFetch,
  DEFAULT_PROD_URL,
  getApiBase,
  getToken,
  isNativeApp,
  setNativeServerUrl,
  setToken,
} from './api';
import { t } from './i18n';
import {
  fireCaregiverLateNotification,
  initNativeNotifications,
  playChime,
  registerDeepLinkAuthListener,
  speakText,
  startSsoLogin,
  syncNativeAlarms,
} from './native';
import {
  BootstrapResponse,
  CareOverviewResponse,
  DailyScheduleResponse,
  DoseSlot,
  Lang,
  LateAlertView,
  Medication,
  User,
} from './types';
import { TodayView } from './components/TodayView';
import { MedicationsView } from './components/MedicationsView';
import { CareView } from './components/CareView';
import { AppSettingsView } from './components/AppSettingsView';
import { AdminView } from './components/AdminView';

type TabKey = 'today' | 'meds' | 'care' | 'app' | 'admin';

export default function App() {
  const [bootstrap, setBootstrap] = useState<BootstrapResponse | null>(null);
  const [user, setUser] = useState<User | null>(null);
  const [authReady, setAuthReady] = useState(false);
  const [tab, setTab] = useState<TabKey>('today');
  const [lang, setLang] = useState<Lang>('fr');
  const [seniorMode, setSeniorMode] = useState(true);
  const [voiceEnabled, setVoiceEnabled] = useState(true);

  // Active patient dossier being viewed (defaults to logged-in user, or any followed patient)
  const [activePatientId, setActivePatientId] = useState<number | null>(null);
  const [schedule, setSchedule] = useState<DailyScheduleResponse | null>(null);
  const [medications, setMedications] = useState<Medication[]>([]);
  const [care, setCare] = useState<CareOverviewResponse | null>(null);
  const [alerts, setAlerts] = useState<LateAlertView[]>([]);
  const [loadingSched, setLoadingSched] = useState(false);

  const [toast, setToast] = useState<string>('');
  const [zoomPhoto, setZoomPhoto] = useState<{ url: string; caption: string } | null>(null);
  const [scheduledAlarmsCount, setScheduledAlarmsCount] = useState(0);
  const [serverUrlInput, setServerUrlInput] = useState(getApiBase() || DEFAULT_PROD_URL);
  const [ssoError, setSsoError] = useState('');

  const notifiedAlertIdsRef = useRef<Set<number>>(new Set());
  const toastTimerRef = useRef<number | null>(null);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
    if (toastTimerRef.current) window.clearTimeout(toastTimerRef.current);
    toastTimerRef.current = window.setTimeout(() => setToast(''), 4200);
  }, []);

  // Apply theme synced from oussamma.tn with automatic WCAG high-contrast button text
  useEffect(() => {
    const theme = bootstrap?.design?.theme || 'mediterranean-day';
    document.documentElement.setAttribute('data-theme', theme);
    const hex = bootstrap?.design?.custom_accent?.trim();
    if (hex && /^#[0-9a-fA-F]{6}$/.test(hex)) {
      document.documentElement.style.setProperty('--accent', hex);
      document.documentElement.style.setProperty('--accent-hover', hex);
      const r = parseInt(hex.slice(1, 3), 16);
      const g = parseInt(hex.slice(3, 5), 16);
      const b = parseInt(hex.slice(5, 7), 16);
      const luma = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
      document.documentElement.style.setProperty(
        '--accent-contrast',
        luma > 0.58 ? '#082032' : '#ffffff',
      );
    }
  }, [bootstrap]);

  // Apply RTL / LTR direction & Senior mode
  useEffect(() => {
    document.documentElement.lang = lang;
    document.documentElement.dir = lang === 'ar' ? 'rtl' : 'ltr';
  }, [lang]);

  // Capture #sso_token from URL hash on Web OR deep link on Android APK
  useEffect(() => {
    const hash = window.location.hash || '';
    const m = hash.match(/sso_token=([^&]+)/);
    if (m && m[1]) {
      setToken(decodeURIComponent(m[1]));
      window.history.replaceState(null, '', window.location.pathname + window.location.search);
    }
    const qs = new URLSearchParams(window.location.search);
    const err = qs.get('sso_error');
    if (err) {
      setSsoError(err);
    }
    const reqTab = qs.get('tab') as TabKey | null;
    if (reqTab && ['today', 'meds', 'care', 'app', 'admin'].includes(reqTab)) {
      setTab(reqTab);
    }
    const reqPatient = qs.get('patient');
    if (reqPatient && !isNaN(Number(reqPatient))) {
      setActivePatientId(Number(reqPatient));
    }

    const unsubDeepLink = registerDeepLinkAuthListener((jwt) => {
      setToken(jwt);
      loadSession();
    });
    return () => unsubDeepLink();
  }, []);

  const loadBootstrap = useCallback(async () => {
    try {
      const b = await apiFetch<BootstrapResponse>('/api/bootstrap');
      setBootstrap(b);
    } catch {
      // offline or unreachable
    }
  }, []);

  const loadSession = useCallback(async () => {
    await loadBootstrap();
    if (!getToken()) {
      setUser(null);
      setAuthReady(true);
      return;
    }
    try {
      const me = await apiFetch<User>('/api/auth/me');
      setUser(me);
      setLang(me.language === 'ar' ? 'ar' : 'fr');
      setSeniorMode(me.senior_mode);
      setVoiceEnabled(me.voice_enabled);
      setActivePatientId((prev) => prev ?? me.id);
    } catch {
      setUser(null);
    } finally {
      setAuthReady(true);
    }
  }, [loadBootstrap]);

  useEffect(() => {
    loadSession();
  }, [loadSession]);

  const targetPatientId = activePatientId ?? user?.id ?? null;

  const refreshPatientData = useCallback(async () => {
    if (!user || !targetPatientId) return;
    setLoadingSched(true);
    try {
      const [sched, meds, careOv, alList] = await Promise.all([
        apiFetch<DailyScheduleResponse>(`/api/patients/${targetPatientId}/schedule`),
        apiFetch<Medication[]>(`/api/patients/${targetPatientId}/medications`),
        apiFetch<CareOverviewResponse>('/api/care/overview'),
        apiFetch<LateAlertView[]>('/api/alerts'),
      ]);
      setSchedule(sched);
      setMedications(meds);
      setCare(careOv);
      setAlerts(alList);

      // Keep Android exact offline alarms synced for logged-in patient
      if (isNativeApp()) {
        syncNativeAlarms(user.id, lang).then(setScheduledAlarmsCount);
      }
    } catch (err: any) {
      if (err.message === 'UNAUTHORIZED') {
        setUser(null);
      }
    } finally {
      setLoadingSched(false);
    }
  }, [user, targetPatientId, lang]);

  useEffect(() => {
    if (user && targetPatientId) {
      refreshPatientData();
    }
  }, [user, targetPatientId, refreshPatientData]);

  // Native Android notification channels + quick-taken action listener
  useEffect(() => {
    if (!user || !isNativeApp()) return;
    initNativeNotifications(async (medId, date, time) => {
      try {
        await apiFetch('/api/doses/confirm', {
          method: 'POST',
          body: JSON.stringify({
            medication_id: medId,
            scheduled_date: date,
            scheduled_time: time,
            status: 'taken',
          }),
        });
        refreshPatientData();
      } catch {
        // ignore
      }
    });
  }, [user, refreshPatientData]);

  // Real-time SSE stream + 30s fallback refresh for caregiver late alerts & live schedule
  useEffect(() => {
    if (!user) return;
    const token = getToken();
    let es: EventSource | null = null;
    if (token) {
      try {
        es = new EventSource(
          `${getApiBase()}/api/events/stream?token=${encodeURIComponent(token)}`,
        );
        es.addEventListener('dose_updated', () => {
          refreshPatientData();
        });
        es.addEventListener('medication_updated', () => {
          refreshPatientData();
        });
        es.addEventListener('alert_updated', () => {
          refreshPatientData();
        });
        es.addEventListener('late_alert', (evt: MessageEvent) => {
          refreshPatientData();
          try {
            const parsed = JSON.parse(evt.data);
            const p = parsed.payload || parsed;
            if (p.patient_id !== user.id && p.alert_id && !notifiedAlertIdsRef.current.has(p.alert_id)) {
              notifiedAlertIdsRef.current.add(p.alert_id);
              fireCaregiverLateNotification({
                id: p.alert_id,
                patient_id: p.patient_id,
                patient_name: p.patient_name || 'Proche',
                patient_phone: p.patient_phone || '',
                medication_id: p.medication_id,
                medication_name: p.medication_name || 'Médicament',
                dosage_label: p.dosage_label || '',
                photo_url: '',
                scheduled_date: p.scheduled_date || '',
                scheduled_time: p.scheduled_time || '',
                delay_minutes: p.delay_minutes || 15,
                status: 'active',
                acknowledged_by_name: null,
                acknowledged_at: null,
                created_at: new Date().toISOString(),
              });
              showToast(`⚠️ Retard médicament : ${p.patient_name} (${p.medication_name})`);
            }
          } catch {
            // ignore
          }
        });
      } catch {
        // SSE optional fallback
      }
    }

    const pollId = window.setInterval(() => {
      refreshPatientData();
    }, 30000);

    return () => {
      es?.close();
      window.clearInterval(pollId);
    };
  }, [user, refreshPatientData, showToast]);

  const handleConfirmDose = async (slot: DoseSlot, status: 'taken' | 'skipped') => {
    await apiFetch('/api/doses/confirm', {
      method: 'POST',
      body: JSON.stringify({
        medication_id: slot.medication_id,
        scheduled_date: slot.scheduled_date,
        scheduled_time: slot.scheduled_time,
        status,
      }),
    });
    await refreshPatientData();
    showToast(
      status === 'taken'
        ? lang === 'ar'
          ? `✅ تم تسجيل أخذ ${slot.medication_name}`
          : `✅ ${slot.medication_name} marqué comme pris !`
        : `${slot.medication_name} marqué non pris.`,
    );
  };

  const handleUndoDose = async (slot: DoseSlot) => {
    await apiFetch('/api/doses/undo', {
      method: 'POST',
      body: JSON.stringify({
        medication_id: slot.medication_id,
        scheduled_date: slot.scheduled_date,
        scheduled_time: slot.scheduled_time,
      }),
    });
    await refreshPatientData();
  };

  const handleSnooze = (slot: DoseSlot) => {
    showToast(
      lang === 'ar'
        ? `⏰ سنذكرك بـ ${slot.medication_name} بعد 5 دقائق`
        : `⏰ Rappel programmé dans 5 minutes pour ${slot.medication_name}`,
    );
    window.setTimeout(() => {
      playChime(true);
      if (voiceEnabled) {
        speakText(
          lang === 'ar'
            ? `تذكير: حان وقت دواء ${slot.medication_name}`
            : `Rappel : n'oubliez pas de prendre ${slot.medication_name}.`,
          lang,
        );
      }
      showToast(`⏰ Rappel : ${slot.medication_name} (${slot.scheduled_time})`);
    }, 5 * 60 * 1000);
  };

  const handleSandboxLogin = async (persona: 'patient' | 'caregiver' | 'superadmin') => {
    try {
      const res = await apiFetch<{ token: string; user: User }>('/api/auth/dev-sandbox', {
        method: 'POST',
        body: JSON.stringify({ persona }),
      });
      setToken(res.token);
      setUser(res.user);
      setActivePatientId(res.user.id);
      setLang(res.user.language === 'ar' ? 'ar' : 'fr');
      setSeniorMode(res.user.senior_mode);
      setVoiceEnabled(res.user.voice_enabled);
    } catch (err: any) {
      showToast(err.message);
    }
  };

  const handleQuickLangToggle = async () => {
    const next: Lang = lang === 'fr' ? 'ar' : 'fr';
    setLang(next);
    if (user) {
      apiFetch<User>('/api/auth/me', {
        method: 'PUT',
        body: JSON.stringify({ language: next }),
      })
        .then(setUser)
        .catch(() => {});
    }
  };

  const handleQuickSeniorToggle = () => {
    const next = !seniorMode;
    setSeniorMode(next);
    if (user) {
      apiFetch<User>('/api/auth/me', {
        method: 'PUT',
        body: JSON.stringify({ senior_mode: next }),
      })
        .then(setUser)
        .catch(() => {});
    }
  };

  const handleLogout = () => {
    setToken(null);
    setUser(null);
    setSchedule(null);
    setCare(null);
    setAlerts([]);
  };

  const isSuperAdmin = user?.roles?.some((r) => r === 'super-admin' || r === 'admin') ?? false;
  const unresolvedAlertsCount = alerts.filter((a) => a.status !== 'resolved').length;

  // =========================================================================
  // LOGIN SCREEN
  // =========================================================================
  if (!authReady) {
    return (
      <div className="login-page">
        <div className="login-card" style={{ textAlign: 'center' }}>
          <h2>Oussamma Meds…</h2>
        </div>
      </div>
    );
  }

  if (!user) {
    return (
      <div className={`login-page ${seniorMode ? 'senior-mode' : ''}`}>
        <div className="login-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 18 }}>
            <div className="brand">
              <div className="brand-icon">
                <Pill size={22} />
              </div>
              <div>
                <div>{t(lang, 'appName')}</div>
                <div style={{ fontSize: '0.75rem', color: 'var(--text-muted)', fontWeight: 600 }}>
                  meds.oussamma.tn
                </div>
              </div>
            </div>
            <button className="btn btn-sm" onClick={handleQuickLangToggle}>
              {lang === 'fr' ? 'العربية' : 'FR'}
            </button>
          </div>

          <h1 style={{ margin: '0 0 8px', fontSize: '1.65rem' }}>{t(lang, 'loginTitle')}</h1>
          <p style={{ color: 'var(--text-secondary)', marginTop: 0, marginBottom: 22 }}>
            {t(lang, 'loginSubtitle')}
          </p>

          {ssoError && (
            <div
              className="badge badge-danger"
              style={{ width: '100%', padding: '10px 14px', borderRadius: 12, marginBottom: 14 }}
            >
              Erreur SSO : {ssoError}
            </div>
          )}

          {isNativeApp() && (
            <div className="field">
              <label>{t(lang, 'serverUrlLabel')}</label>
              <div style={{ display: 'flex', gap: 8 }}>
                <input
                  className="input"
                  value={serverUrlInput}
                  onChange={(e) => setServerUrlInput(e.target.value)}
                />
                <button
                  className="btn btn-sm"
                  onClick={() => {
                    setNativeServerUrl(serverUrlInput);
                    loadBootstrap();
                    showToast('URL serveur mise à jour.');
                  }}
                >
                  OK
                </button>
              </div>
            </div>
          )}

          <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
            {(bootstrap?.sso_providers || [
              { slug: 'oussamma', name: 'oussamma.tn', provider_type: 'oussamma', is_primary: true, configured: true },
            ]).map((p) => (
              <button
                key={p.slug}
                className="btn btn-primary"
                style={{ width: '100%', padding: '15px 18px', fontSize: '1.08rem' }}
                disabled={!p.configured}
                onClick={() => startSsoLogin(p.slug)}
              >
                <Shield size={20} />
                {p.configured
                  ? `${t(lang, 'loginWithSso')} ${p.name}`
                  : `${p.name} — ${t(lang, 'ssoNotConfigured')}`}
              </button>
            ))}
          </div>

          {bootstrap?.apk_available && !isNativeApp() && (
            <a
              href="/api/download/apk"
              download="oussamma-meds.apk"
              className="btn btn-soft"
              style={{ width: '100%', marginTop: 14 }}
            >
              <Download size={18} />
              {t(lang, 'downloadApk')}
            </a>
          )}

          {bootstrap?.allow_dev_sandbox && (
            <div
              style={{
                marginTop: 22,
                paddingTop: 18,
                borderTop: '1px solid var(--border-subtle)',
              }}
            >
              <div style={{ fontSize: '0.84rem', fontWeight: 800, color: 'var(--text-muted)', marginBottom: 10 }}>
                {t(lang, 'sandboxTitle')}
              </div>
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                <button className="btn btn-sm btn-success" onClick={() => handleSandboxLogin('patient')}>
                  👴 {t(lang, 'sandboxPatient')}
                </button>
                <button className="btn btn-sm" onClick={() => handleSandboxLogin('caregiver')}>
                  👨‍👩‍👧 {t(lang, 'sandboxCaregiver')}
                </button>
                <button className="btn btn-sm btn-soft" onClick={() => handleSandboxLogin('superadmin')}>
                  🛡️ {t(lang, 'sandboxAdmin')}
                </button>
              </div>
            </div>
          )}
        </div>
        {toast && <div className="toast">{toast}</div>}
      </div>
    );
  }

  // =========================================================================
  // AUTHENTICATED APPLICATION
  // =========================================================================
  const navItems: { key: TabKey; label: string; icon: React.ReactNode; badge?: number }[] = [
    {
      key: 'today',
      label: t(lang, 'tabToday'),
      icon: <CalendarCheck size={22} />,
      badge: schedule?.overdue_count || undefined,
    },
    { key: 'meds', label: t(lang, 'tabMeds'), icon: <Pill size={22} /> },
    {
      key: 'care',
      label: t(lang, 'tabCare'),
      icon: <Users size={22} />,
      badge: unresolvedAlertsCount || undefined,
    },
    { key: 'app', label: t(lang, 'tabApp'), icon: <Smartphone size={22} /> },
    ...(isSuperAdmin
      ? [{ key: 'admin' as TabKey, label: t(lang, 'tabAdmin'), icon: <Shield size={22} /> }]
      : []),
  ];

  const hasFollowedPatients = (care?.following?.length ?? 0) > 0;
  const activePatientName =
    schedule?.patient?.display_name ||
    (targetPatientId === user.id ? user.display_name : 'Patient');

  return (
    <div className={`app-shell ${seniorMode ? 'senior-mode' : ''}`}>
      {/* Top Bar */}
      <header className="topbar no-print">
        <div className="topbar-inner">
          <div className="brand">
            <div className="brand-icon">
              <Pill size={20} />
            </div>
            <div>
              <div>{t(lang, 'appName')}</div>
              <div style={{ fontSize: '0.72rem', color: 'var(--text-muted)', fontWeight: 600 }}>
                {user.display_name}
              </div>
            </div>
          </div>

          <nav className="desktop-nav">
            {navItems.map((it) => (
              <button
                key={it.key}
                className={`btn btn-sm ${tab === it.key ? 'btn-primary' : 'btn-ghost'}`}
                onClick={() => setTab(it.key)}
              >
                {it.icon}
                {it.label}
                {it.badge ? (
                  <span className="badge badge-danger" style={{ padding: '2px 7px', fontSize: '0.75rem' }}>
                    {it.badge}
                  </span>
                ) : null}
              </button>
            ))}
          </nav>

          <div className="topbar-actions">
            <button
              className="btn btn-sm"
              onClick={handleQuickLangToggle}
              title="Français / العربية"
            >
              {lang === 'fr' ? 'عربي' : 'FR'}
            </button>
            <button
              className={`btn btn-sm ${seniorMode ? 'btn-soft' : ''}`}
              onClick={handleQuickSeniorToggle}
              title={t(lang, 'seniorMode')}
            >
              <Eye size={16} />
              <span dir="ltr" style={{ display: 'inline' }}>A+</span>
            </button>
            <button
              className="btn btn-sm btn-ghost"
              onClick={() => setVoiceEnabled((v) => !v)}
              title={voiceEnabled ? t(lang, 'voiceOn') : t(lang, 'voiceOff')}
            >
              {voiceEnabled ? <Volume2 size={18} /> : <VolumeX size={18} />}
            </button>
            <button className="btn btn-sm btn-ghost" onClick={handleLogout} title={t(lang, 'logout')}>
              <LogOut size={18} />
            </button>
          </div>
        </div>
      </header>

      <main className="main-container">
        {/* Global Active Late Alert Top Strip for Caregivers */}
        {unresolvedAlertsCount > 0 && tab !== 'care' && (
          <div
            className="alert-card no-print"
            style={{ cursor: 'pointer', marginBottom: 14 }}
            onClick={() => setTab('care')}
          >
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, fontWeight: 800, color: 'var(--danger)' }}>
              <BellRing size={22} />
              {lang === 'ar'
                ? `⚠️ ${unresolvedAlertsCount} تنبيه تأخير دواء — اضغط للاتصال والمتابعة`
                : `⚠️ ${unresolvedAlertsCount} alerte(s) de retard médicament — Cliquez pour appeler !`}
            </div>
            <button className="btn btn-sm btn-danger">
              {lang === 'ar' ? 'عرض واتصال' : 'Voir & Appeler'}
            </button>
          </div>
        )}

        {/* Patient Dossier Switcher (Unified Dual-Role: Switch between Myself & Followed Patients) */}
        {(tab === 'today' || tab === 'meds') && (hasFollowedPatients || targetPatientId !== user.id) && (
          <div className="patient-switcher no-print">
            <span style={{ fontSize: '0.85rem', fontWeight: 700, color: 'var(--text-muted)' }}>
              {t(lang, 'viewingPatient')}
            </span>
            <button
              className={`switcher-chip ${targetPatientId === user.id ? 'active' : ''}`}
              onClick={() => setActivePatientId(user.id)}
            >
              👤 {t(lang, 'myself')}
            </button>
            {(care?.following || []).map((fp) => (
              <button
                key={fp.patient.id}
                className={`switcher-chip ${targetPatientId === fp.patient.id ? 'active' : ''}`}
                onClick={() => setActivePatientId(fp.patient.id)}
              >
                ❤️ {fp.relation_label} ({fp.patient.display_name})
                {fp.today_overdue > 0 && (
                  <span className="badge badge-danger" style={{ padding: '1px 7px', fontSize: '0.72rem' }}>
                    {fp.today_overdue}
                  </span>
                )}
              </button>
            ))}
          </div>
        )}

        {/* Active View */}
        {tab === 'today' && (
          <TodayView
            schedule={schedule}
            lang={lang}
            voiceEnabled={voiceEnabled}
            loading={loadingSched}
            onConfirm={handleConfirmDose}
            onUndo={handleUndoDose}
            onSnooze={handleSnooze}
            onAddMedClick={() => setTab('meds')}
            onZoomPhoto={(url, caption) => setZoomPhoto({ url, caption })}
          />
        )}

        {tab === 'meds' && targetPatientId && (
          <MedicationsView
            patientId={targetPatientId}
            patientName={activePatientName}
            canEdit={schedule?.can_edit ?? true}
            medications={medications}
            lang={lang}
            onChanged={refreshPatientData}
            onZoomPhoto={(url, caption) => setZoomPhoto({ url, caption })}
            onToast={showToast}
          />
        )}

        {tab === 'care' && (
          <CareView
            care={care}
            alerts={alerts}
            lang={lang}
            onRefresh={refreshPatientData}
            onSelectPatient={(pid, goTab) => {
              setActivePatientId(pid);
              setTab(goTab);
            }}
            onToast={showToast}
          />
        )}

        {tab === 'app' && (
          <AppSettingsView
            user={user}
            bootstrap={bootstrap}
            lang={lang}
            scheduledAlarmsCount={scheduledAlarmsCount}
            onUserUpdated={(u) => {
              setUser(u);
              setLang(u.language === 'ar' ? 'ar' : 'fr');
              setSeniorMode(u.senior_mode);
              setVoiceEnabled(u.voice_enabled);
              refreshPatientData();
            }}
            onAlarmsSynced={setScheduledAlarmsCount}
            onToast={showToast}
          />
        )}

        {tab === 'admin' && isSuperAdmin && (
          <AdminView
            lang={lang}
            onInspectPatient={(pid, goTab) => {
              setActivePatientId(pid);
              setTab(goTab);
            }}
            onToast={showToast}
          />
        )}
      </main>

      {/* Mobile Bottom Navigation */}
      <nav className="bottom-nav no-print">
        {navItems.map((it) => (
          <button
            key={it.key}
            className={`bottom-nav-btn ${tab === it.key ? 'active' : ''}`}
            onClick={() => setTab(it.key)}
          >
            {it.icon}
            <span>{it.label}</span>
            {it.badge ? <span className="nav-badge">{it.badge}</span> : null}
          </button>
        ))}
      </nav>

      {/* Fullscreen Photo Lightbox for Elderly Visibility */}
      {zoomPhoto && (
        <div className="modal-backdrop" onClick={() => setZoomPhoto(null)}>
          <div
            className="modal-card"
            style={{ maxWidth: 540, textAlign: 'center' }}
            onClick={(e) => e.stopPropagation()}
          >
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 12 }}>
              <h2 style={{ margin: 0 }}>{zoomPhoto.caption}</h2>
              <button className="btn btn-sm btn-ghost" onClick={() => setZoomPhoto(null)}>
                <X size={22} />
              </button>
            </div>
            <img
              src={zoomPhoto.url}
              alt={zoomPhoto.caption}
              style={{ width: '100%', maxHeight: '70vh', objectFit: 'contain', borderRadius: 16 }}
            />
          </div>
        </div>
      )}

      {/* Toast */}
      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}
