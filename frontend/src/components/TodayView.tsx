import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  Bell,
  CheckCircle2,
  Clock,
  PlusCircle,
  RotateCcw,
  Sun,
  Sunrise,
  Sunset,
  Moon,
  Volume2,
  XCircle,
} from 'lucide-react';
import { apiFetch } from '../api';
import { DailyScheduleResponse, DoseSlot, Lang, Medication } from '../types';
import { buildSpokenReminder, formatUnit, t } from '../i18n';
import { playChime, speakText } from '../native';
import { PillAvatar } from './PillAvatar';

interface Props {
  schedule: DailyScheduleResponse | null;
  medications: Medication[];
  lang: Lang;
  voiceEnabled: boolean;
  loading: boolean;
  onConfirm: (slot: DoseSlot, status: 'taken' | 'skipped') => Promise<void>;
  onUndo: (slot: DoseSlot) => Promise<void>;
  onSnooze: (slot: DoseSlot) => void;
  onAddMedClick: () => void;
  onZoomPhoto: (url: string, caption: string) => void;
  onToast: (msg: string) => void;
}

const PERIOD_META: Record<
  DoseSlot['period'],
  { labelKey: 'morning' | 'midday' | 'afternoon' | 'evening'; icon: React.ReactNode; range: string }
> = {
  morning: { labelKey: 'morning', icon: <Sunrise size={22} color="#f59e0b" />, range: '05:00 – 10:59' },
  midday: { labelKey: 'midday', icon: <Sun size={22} color="#eab308" />, range: '11:00 – 13:59' },
  afternoon: { labelKey: 'afternoon', icon: <Sunset size={22} color="#ea580c" />, range: '14:00 – 17:59' },
  evening: { labelKey: 'evening', icon: <Moon size={22} color="#6366f1" />, range: '18:00 – 23:59' },
};

function formatCountdown(minutesDelta: number, lang: Lang): string {
  const mins = Math.max(0, Math.abs(minutesDelta));
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  if (h === 0) return `${m} ${t(lang, 'minutesLeft')}`;
  return lang === 'ar' ? `${h} س ${m} د` : `${h}h ${m.toString().padStart(2, '0')}`;
}

export const TodayView: React.FC<Props> = ({
  schedule,
  medications,
  lang,
  voiceEnabled,
  loading,
  onConfirm,
  onUndo,
  onSnooze,
  onAddMedClick,
  onZoomPhoto,
  onToast,
}) => {
  const [nowClock, setNowClock] = useState<string>('');
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [symptomBusy, setSymptomBusy] = useState(false);

  useEffect(() => {
    const updateClock = () => {
      try {
        const tz = schedule?.timezone || 'Africa/Tunis';
        const formatted = new Intl.DateTimeFormat(lang === 'ar' ? 'ar-TN' : 'fr-FR', {
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit',
          hour12: false,
          timeZone: tz,
        }).format(new Date());
        setNowClock(formatted);
      } catch {
        setNowClock(new Date().toLocaleTimeString());
      }
    };
    updateClock();
    const id = window.setInterval(updateClock, 1000);
    return () => window.clearInterval(id);
  }, [schedule?.timezone, lang]);

  const handleConfirm = async (slot: DoseSlot, status: 'taken' | 'skipped') => {
    setBusyKey(slot.slot_key);
    try {
      await onConfirm(slot, status);
      if (status === 'taken') {
        playChime(false);
        if (voiceEnabled) {
          speakText(
            lang === 'ar'
              ? `أحسنت، تم تسجيل أخذ ${slot.medication_name}`
              : `Très bien, ${slot.medication_name} enregistré.`,
            lang,
          );
        }
      }
    } finally {
      setBusyKey(null);
    }
  };

  const handleSpeak = (slot: DoseSlot) => {
    const phrase = buildSpokenReminder(
      lang,
      slot.medication_name,
      slot.dosage_label || formatUnit(lang, slot.quantity, slot.unit),
      slot.scheduled_time,
      slot.instructions,
    );
    speakText(phrase, lang);
  };

  if (loading && !schedule) {
    return (
      <div className="card" style={{ textAlign: 'center', padding: 40 }}>
        <Clock size={36} style={{ opacity: 0.5 }} />
        <p style={{ fontWeight: 700 }}>Chargement du planning…</p>
      </div>
    );
  }

  if (!schedule) return null;

  const urgent = schedule.urgent_slot;
  const periods: DoseSlot['period'][] = ['morning', 'midday', 'afternoon', 'evening'];
  const grouped = periods
    .map((p) => ({
      period: p,
      slots: schedule.slots.filter((s) => s.period === p),
    }))
    .filter((g) => g.slots.length > 0);

  return (
    <div>
      {/* Giant Live Clock & Progress Banner */}
      <div className="clock-banner">
        <div>
          <div style={{ fontSize: '0.92rem', opacity: 0.9, fontWeight: 700 }}>
            {schedule.patient.display_name} · {schedule.date}
          </div>
          <div className="clock-digits">{nowClock || schedule.local_time}</div>
          {schedule.next_slot && !urgent && (
            <div style={{ marginTop: 8, fontWeight: 700, fontSize: '1.05rem' }}>
              ⏰ {t(lang, 'nextDoseIn')} {formatCountdown(schedule.next_slot.minutes_delta, lang)} —{' '}
              <strong>
                {schedule.next_slot.scheduled_time} · {schedule.next_slot.medication_name}
              </strong>
            </div>
          )}
        </div>
        <div style={{ minWidth: 190, flex: '0 1 240px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', fontWeight: 800, marginBottom: 6 }}>
            <span>
              {schedule.taken_count} / {schedule.total_count} {t(lang, 'statusTaken')}
            </span>
            <span>{schedule.adherence_pct}%</span>
          </div>
          <div className="progress-track">
            <div className="progress-fill" style={{ width: `${schedule.adherence_pct}%` }} />
          </div>
        </div>
      </div>

      {/* HERO CARD: Current Due or Overdue Medication */}
      {urgent && (
        <div
          className={`hero-dose-card ${
            urgent.status === 'overdue' ? 'is-overdue' : 'is-due'
          }`}
        >
          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: 10,
              marginBottom: 16,
              flexWrap: 'wrap',
            }}
          >
            <div
              className={`badge ${urgent.status === 'overdue' ? 'badge-danger' : 'badge-warning'}`}
              style={{ fontSize: '1rem', padding: '8px 16px' }}
            >
              {urgent.status === 'overdue' ? <AlertTriangle size={20} /> : <Bell size={20} />}
              {urgent.status === 'overdue'
                ? `${t(lang, 'overdueTitle')} (+${urgent.minutes_delta} ${t(lang, 'minutesLate')})`
                : t(lang, 'takeNowTitle')}
            </div>
            <button className="btn btn-soft" onClick={() => handleSpeak(urgent)}>
              <Volume2 size={20} />
              {t(lang, 'btnListen')}
            </button>
          </div>

          <div className="hero-dose-grid">
            <PillAvatar
              photoUrl={urgent.photo_url}
              colorTag={urgent.color_tag}
              name={urgent.medication_name}
              size="lg"
              onZoom={onZoomPhoto}
            />

            <div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 12, flexWrap: 'wrap' }}>
                <span
                  style={{
                    fontSize: '1.65rem',
                    fontWeight: 900,
                    padding: '4px 14px',
                    borderRadius: 12,
                    background: 'var(--bg-surface)',
                    fontVariantNumeric: 'tabular-nums',
                  }}
                >
                  🕒 {urgent.scheduled_time}
                </span>
                <span
                  className="badge"
                  style={{
                    background: `${urgent.color_tag}22`,
                    color: urgent.color_tag,
                    border: `2px solid ${urgent.color_tag}`,
                    fontSize: '1.05rem',
                    padding: '6px 14px',
                  }}
                >
                  💊 {urgent.dosage_label || formatUnit(lang, urgent.quantity, urgent.unit)}
                </span>
              </div>

              <h1 style={{ margin: '12px 0 8px', fontSize: '2rem', lineHeight: 1.15 }}>
                {urgent.medication_name}
              </h1>

              {urgent.instructions && (
                <div
                  style={{
                    padding: '12px 16px',
                    borderRadius: 14,
                    background: 'var(--bg-surface)',
                    fontWeight: 700,
                    fontSize: '1.05rem',
                    marginBottom: 16,
                  }}
                >
                  ℹ️ {urgent.instructions}
                </div>
              )}

              <button
                className="btn-giant-take"
                disabled={busyKey === urgent.slot_key}
                onClick={() => handleConfirm(urgent, 'taken')}
              >
                <CheckCircle2 size={30} />
                {t(lang, 'btnTaken')}
              </button>

              <div style={{ display: 'flex', gap: 10, marginTop: 12, flexWrap: 'wrap' }}>
                <button
                  className="btn"
                  style={{ flex: 1 }}
                  onClick={() => onSnooze(urgent)}
                >
                  <Clock size={18} />
                  {t(lang, 'btnSnooze')}
                </button>
                <button
                  className="btn btn-ghost"
                  disabled={busyKey === urgent.slot_key}
                  onClick={() => handleConfirm(urgent, 'skipped')}
                >
                  <XCircle size={18} />
                  {t(lang, 'btnSkip')}
                </button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Empty state or All done celebration */}
      {schedule.total_count === 0 ? (
        <div className="card" style={{ textAlign: 'center', padding: 36 }}>
          <h2 style={{ marginTop: 0 }}>{t(lang, 'noMedsYet')}</h2>
          {schedule.can_edit && (
            <button className="btn btn-primary" style={{ marginTop: 10 }} onClick={onAddMedClick}>
              <PlusCircle size={20} />
              {t(lang, 'addFirstMed')}
            </button>
          )}
        </div>
      ) : (
        schedule.taken_count === schedule.total_count && (
          <div
            className="card"
            style={{
              borderColor: 'var(--success)',
              background: 'var(--success-soft)',
              display: 'flex',
              alignItems: 'center',
              gap: 14,
              marginBottom: 16,
            }}
          >
            <CheckCircle2 size={34} color="var(--success)" />
            <strong style={{ fontSize: '1.15rem', color: 'var(--success)' }}>
              {t(lang, 'allDoneToday')}
            </strong>
          </div>
        )
      )}

      {/* Visual Explanatory Day Timeline grouped by Period */}
      {grouped.map(({ period, slots }) => {
        const meta = PERIOD_META[period];
        return (
          <div key={period}>
            <div className="period-header">
              {meta.icon}
              <span>{t(lang, meta.labelKey)}</span>
              <span style={{ fontSize: '0.85rem', color: 'var(--text-muted)', fontWeight: 600 }}>
                ({meta.range})
              </span>
            </div>

            {slots.map((slot) => {
              const isTaken = slot.status === 'taken';
              const isSkipped = slot.status === 'skipped';
              const isOverdue = slot.status === 'overdue';
              const isDue = slot.status === 'due_now';

              return (
                <div key={slot.slot_key} className={`slot-row status-${slot.status}`}>
                  <div className="slot-time-pill">{slot.scheduled_time}</div>

                  <PillAvatar
                    photoUrl={slot.photo_url}
                    colorTag={slot.color_tag}
                    name={slot.medication_name}
                    size="sm"
                    onZoom={onZoomPhoto}
                  />

                  <div style={{ flex: '1 1 200px', minWidth: 180 }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                      <strong style={{ fontSize: '1.15rem' }}>{slot.medication_name}</strong>
                      <span
                        className="badge"
                        style={{
                          background: `${slot.color_tag}1e`,
                          color: slot.color_tag,
                        }}
                      >
                        {slot.dosage_label || formatUnit(lang, slot.quantity, slot.unit)}
                      </span>
                    </div>

                    {slot.instructions && (
                      <div style={{ fontSize: '0.9rem', color: 'var(--text-secondary)', marginTop: 3 }}>
                        {slot.instructions}
                      </div>
                    )}

                    <div style={{ display: 'flex', gap: 8, alignItems: 'center', marginTop: 6, flexWrap: 'wrap' }}>
                      {isTaken && (
                        <span className="badge badge-success">
                          <CheckCircle2 size={15} />
                          {t(lang, 'statusTaken')}
                          {slot.taken_at
                            ? ` · ${new Date(slot.taken_at).toLocaleTimeString([], {
                                hour: '2-digit',
                                minute: '2-digit',
                              })}`
                            : ''}
                          {slot.delay_minutes !== null && Math.abs(slot.delay_minutes) > 2
                            ? ` (${slot.delay_minutes > 0 ? '+' : ''}${slot.delay_minutes} min)`
                            : ''}
                        </span>
                      )}
                      {isSkipped && <span className="badge badge-neutral">{t(lang, 'statusSkipped')}</span>}
                      {isOverdue && (
                        <span className="badge badge-danger">
                          <AlertTriangle size={15} />
                          {t(lang, 'statusOverdue')} (+{slot.minutes_delta} min)
                        </span>
                      )}
                      {isDue && (
                        <span className="badge badge-warning">
                          <Bell size={15} />
                          {t(lang, 'statusDueNow')}
                        </span>
                      )}
                      {slot.status === 'upcoming' && (
                        <span className="badge badge-accent">
                          <Clock size={15} />
                          {t(lang, 'statusUpcoming')} ({formatCountdown(slot.minutes_delta, lang)})
                        </span>
                      )}
                      {slot.confirmed_by_name && isTaken && (
                        <span style={{ fontSize: '0.82rem', color: 'var(--text-muted)' }}>
                          {t(lang, 'confirmedBy')} {slot.confirmed_by_name}
                        </span>
                      )}
                    </div>
                  </div>

                  <div style={{ display: 'flex', gap: 8, alignItems: 'center', marginInlineStart: 'auto' }}>
                    <button
                      className="btn btn-sm btn-ghost"
                      title={t(lang, 'btnListen')}
                      onClick={() => handleSpeak(slot)}
                    >
                      <Volume2 size={18} />
                    </button>

                    {!isTaken && !isSkipped ? (
                      <button
                        className="btn btn-success"
                        disabled={busyKey === slot.slot_key}
                        onClick={() => handleConfirm(slot, 'taken')}
                      >
                        <CheckCircle2 size={20} />
                        {t(lang, 'statusTaken')}
                      </button>
                    ) : (
                      <button
                        className="btn btn-sm"
                        disabled={busyKey === slot.slot_key}
                        onClick={() => onUndo(slot)}
                      >
                        <RotateCcw size={16} />
                        {t(lang, 'btnUndo')}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        );
      })}

      {/* Low Stock Alert */}
      {medications.some((m) => m.active && m.stock_remaining !== null && m.stock_remaining <= 5) && (
        <div
          className="card"
          style={{
            marginTop: 18,
            borderColor: 'var(--warning)',
            background: 'var(--warning-soft)',
          }}
        >
          <div style={{ fontWeight: 800, marginBottom: 6 }}>
            ⚠️ {lang === 'ar' ? 'تنبيه نفاد المخزون (تحتاج تجديد الوصفة)' : 'Stock faible — Pensez à renouveler l’ordonnance'}
          </div>
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            {medications
              .filter((m) => m.active && m.stock_remaining !== null && m.stock_remaining <= 5)
              .map((m) => (
                <span key={m.id} className="badge badge-warning">
                  💊 {m.name} : {m.stock_remaining} {lang === 'ar' ? 'متبقية' : 'restant(s)'}
                </span>
              ))}
          </div>
        </div>
      )}

      {/* 1-Tap Parkinson State Journal (ON / OFF / Tremor) */}
      <div className="card" style={{ marginTop: 18 }}>
        <div style={{ fontWeight: 800, marginBottom: 10 }}>
          🩺 {lang === 'ar' ? 'كيف حالك الآن؟ (يُضاف لتقرير الطبيب)' : 'Comment vous sentez-vous ? (Journal Parkinson)'}
        </div>
        <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
          {[
            {
              key: 'good',
              label: lang === 'ar' ? '😊 بخير (ON)' : '😊 Bien (ON)',
              cls: 'btn-success',
            },
            {
              key: 'off',
              label: lang === 'ar' ? '🥶 صعوبة حركة (OFF)' : '🥶 Bloqué (OFF)',
              cls: 'btn-soft',
            },
            {
              key: 'tremor',
              label: lang === 'ar' ? '🫨 رعشة' : '🫨 Tremblements',
              cls: 'btn',
            },
          ].map((item) => (
            <button
              key={item.key}
              className={`btn ${item.cls}`}
              style={{ flex: '1 1 140px', padding: '12px 14px' }}
              disabled={symptomBusy}
              onClick={async () => {
                setSymptomBusy(true);
                try {
                  await apiFetch(`/api/patients/${schedule.patient.id}/symptoms`, {
                    method: 'POST',
                    body: JSON.stringify({ state: item.key }),
                  });
                  onToast(
                    lang === 'ar'
                      ? `✅ تم تسجيل الحالة: ${item.label}`
                      : `✅ État enregistré pour le neurologue : ${item.label}`,
                  );
                } catch (err: any) {
                  onToast(err.message);
                } finally {
                  setSymptomBusy(false);
                }
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
};
