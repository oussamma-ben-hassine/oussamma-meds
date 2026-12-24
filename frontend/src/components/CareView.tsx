import React, { useState } from 'react';
import {
  AlertTriangle,
  Bell,
  Calendar,
  Check,
  CheckCircle2,
  Copy,
  FileText,
  KeyRound,
  MessageCircle,
  PhoneCall,
  Pill,
  Printer,
  RefreshCw,
  Share2,
  Sparkles,
  Trash2,
  UserPlus,
  Users,
  X,
} from 'lucide-react';
import { apiFetch } from '../api';
import { t } from '../i18n';
import {
  CareOverviewResponse,
  HistoryResponse,
  Lang,
  LateAlertView,
} from '../types';
import { PillAvatar } from './PillAvatar';

interface Props {
  care: CareOverviewResponse | null;
  alerts: LateAlertView[];
  lang: Lang;
  onRefresh: () => Promise<void>;
  onSelectPatient: (patientId: number, goTab: 'today' | 'meds') => void;
  onToast: (msg: string) => void;
}

export const CareView: React.FC<Props> = ({
  care,
  alerts,
  lang,
  onRefresh,
  onSelectPatient,
  onToast,
}) => {
  const [followCode, setFollowCode] = useState('');
  const [followRelation, setFollowRelation] = useState('Papa');
  const [inviteEmail, setInviteEmail] = useState('');
  const [inviteRelation, setInviteRelation] = useState('Fils / Fille');
  const [inviteCanEdit, setInviteCanEdit] = useState(true);
  const [inviteAlerts, setInviteAlerts] = useState(true);
  const [copied, setCopied] = useState(false);
  const [report, setReport] = useState<HistoryResponse | null>(null);
  const [aiInsights, setAiInsights] = useState<string>('');
  const [aiInsightsLoading, setAiInsightsLoading] = useState(false);
  const [aiChatPatient, setAiChatPatient] = useState<{ id: number; name: string } | null>(null);
  const [aiQuestion, setAiQuestion] = useState('');
  const [aiAnswer, setAiAnswer] = useState('');
  const [aiAskLoading, setAiAskLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [newSeniorName, setNewSeniorName] = useState('');
  const [newSeniorPhone, setNewSeniorPhone] = useState('');
  const [newSeniorLang, setNewSeniorLang] = useState<Lang>('fr');
  const [generatedCode, setGeneratedCode] = useState<{ code: string; name: string } | null>(null);
  const [sharedLink, setSharedLink] = useState<{ url: string; name: string; patientId?: number } | null>(null);

  const handleSharePatientLink = async (patientId?: number, regenerate = false) => {
    try {
      const res = await apiFetch<{ url: string; patient_name: string; patient_id: number }>(
        '/api/care/share-link',
        {
          method: 'POST',
          body: JSON.stringify({ patient_id: patientId ?? null, regenerate }),
        },
      );
      setSharedLink({ url: res.url, name: res.patient_name, patientId: res.patient_id });
      await navigator.clipboard?.writeText(res.url).catch(() => {});
      if (navigator.share && !regenerate) {
        navigator
          .share({
            title: `Suivi médicaments — ${res.patient_name}`,
            text: `Cliquez sur ce lien pour suivre les médicaments de ${res.patient_name} sur Oussamma Meds :`,
            url: res.url,
          })
          .catch(() => {});
      }
      onToast(`🔗 Lien de suivi pour ${res.patient_name} copié !`);
    } catch (err: any) {
      onToast(err.message);
    }
  };

  const unresolvedAlerts = alerts.filter((a) => a.status !== 'resolved');

  const handleCopyCode = () => {
    if (!care?.my_invite_code) return;
    navigator.clipboard?.writeText(care.my_invite_code).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };

  const handleFollowByCode = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!followCode.trim()) return;
    setBusy(true);
    try {
      const res = await apiFetch<{ patient_name: string }>('/api/care/follow-by-code', {
        method: 'POST',
        body: JSON.stringify({
          invite_code: followCode.trim(),
          relation_label: followRelation.trim() || 'Proche',
        }),
      });
      setFollowCode('');
      await onRefresh();
      onToast(`Vous suivez maintenant ${res.patient_name} !`);
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setBusy(false);
    }
  };

  const handleInviteCaregiver = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!inviteEmail.trim()) return;
    setBusy(true);
    try {
      await apiFetch('/api/care/invite-caregiver', {
        method: 'POST',
        body: JSON.stringify({
          caregiver_email: inviteEmail.trim(),
          relation_label: inviteRelation.trim() || 'Proche',
          can_edit: inviteCanEdit,
          alert_enabled: inviteAlerts,
        }),
      });
      setInviteEmail('');
      await onRefresh();
      onToast('Proche ajouté à votre suivi !');
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setBusy(false);
    }
  };

  const handleAck = async (alertId: number) => {
    try {
      await apiFetch(`/api/alerts/${alertId}/acknowledge`, { method: 'POST' });
      await onRefresh();
      onToast('Alerte prise en charge.');
    } catch (err: any) {
      onToast(err.message);
    }
  };

  const handleConfirmFromAlert = async (al: LateAlertView) => {
    try {
      await apiFetch('/api/doses/confirm', {
        method: 'POST',
        body: JSON.stringify({
          medication_id: al.medication_id,
          scheduled_date: al.scheduled_date,
          scheduled_time: al.scheduled_time,
          status: 'taken',
          note: 'Confirmé après appel téléphonique',
        }),
      });
      await onRefresh();
      onToast(`Prise de ${al.medication_name} confirmée pour ${al.patient_name} !`);
    } catch (err: any) {
      onToast(err.message);
    }
  };

  const handleToggleLink = async (id: number, patch: { can_edit?: boolean; alert_enabled?: boolean }) => {
    try {
      await apiFetch(`/api/care/links/${id}`, {
        method: 'PUT',
        body: JSON.stringify(patch),
      });
      await onRefresh();
    } catch (err: any) {
      onToast(err.message);
    }
  };

  const handleDeleteLink = async (id: number) => {
    if (!window.confirm('Retirer ce lien de suivi ?')) return;
    try {
      await apiFetch(`/api/care/links/${id}`, { method: 'DELETE' });
      await onRefresh();
    } catch (err: any) {
      onToast(err.message);
    }
  };

  const openNeuroReport = async (patientId: number) => {
    try {
      const data = await apiFetch<HistoryResponse>(`/api/patients/${patientId}/history?days=14`);
      setReport(data);
    } catch (err: any) {
      onToast(err.message);
    }
  };

  return (
    <div>
      {/* 1. ACTIVE LATE ALERTS */}
      <div className="card" style={{ marginBottom: 18 }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 14 }}>
          <h2 style={{ margin: 0, display: 'flex', alignItems: 'center', gap: 10 }}>
            <AlertTriangle size={24} color="var(--danger)" />
            {t(lang, 'activeAlertsTitle')}
          </h2>
          <span className={`badge ${unresolvedAlerts.length > 0 ? 'badge-danger' : 'badge-success'}`}>
            {unresolvedAlerts.length}
          </span>
        </div>

        {unresolvedAlerts.length === 0 ? (
          <div style={{ color: 'var(--success)', fontWeight: 700, display: 'flex', alignItems: 'center', gap: 8 }}>
            <CheckCircle2 size={20} />
            {t(lang, 'noActiveAlerts')}
          </div>
        ) : (
          unresolvedAlerts.map((al) => (
            <div key={al.id} className="alert-card">
              <div style={{ display: 'flex', gap: 12, alignItems: 'center', flex: '1 1 260px' }}>
                <PillAvatar photoUrl={al.photo_url} colorTag="#dc2626" name={al.medication_name} size="sm" />
                <div>
                  <div style={{ fontWeight: 900, fontSize: '1.1rem', color: 'var(--danger)' }}>
                    {al.patient_name} — +{al.delay_minutes} {t(lang, 'minutesLate')}
                  </div>
                  <div style={{ fontWeight: 700 }}>
                    💊 {al.medication_name} ({al.dosage_label}) · Prévu à {al.scheduled_time}
                  </div>
                  {al.acknowledged_by_name && (
                    <div style={{ fontSize: '0.84rem', color: 'var(--text-secondary)', marginTop: 4 }}>
                      ✓ Pris en charge par {al.acknowledged_by_name}
                    </div>
                  )}
                </div>
              </div>

              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                {al.patient_phone && (
                  <a href={`tel:${al.patient_phone}`} className="btn btn-danger">
                    <PhoneCall size={18} />
                    {t(lang, 'callNow')} ({al.patient_phone})
                  </a>
                )}
                <button className="btn btn-success" onClick={() => handleConfirmFromAlert(al)}>
                  <CheckCircle2 size={18} />
                  {t(lang, 'confirmAfterCall')}
                </button>
                {al.status === 'active' && (
                  <button className="btn btn-sm" onClick={() => handleAck(al.id)}>
                    {t(lang, 'ackAlert')}
                  </button>
                )}
              </div>
            </div>
          ))
        )}
      </div>

      {/* 2. PATIENTS I FOLLOW (MULTI-PATIENT CAREGIVER DASHBOARD) */}
      <div className="card" style={{ marginBottom: 18 }}>
        <h2 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 10 }}>
          <Users size={24} color="var(--accent)" />
          {t(lang, 'careFollowingTitle')} ({care?.following.length ?? 0})
        </h2>

        {care && care.following.length > 0 && (
          <div className="grid-2" style={{ marginBottom: 18 }}>
            {care.following.map((card) => (
              <div
                key={card.link_id}
                style={{
                  border: `2px solid ${card.today_overdue > 0 ? 'var(--danger)' : 'var(--border-subtle)'}`,
                  borderRadius: 18,
                  padding: 16,
                  background: 'var(--bg-canvas)',
                }}
              >
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 8 }}>
                  <div>
                    <div style={{ fontSize: '0.82rem', fontWeight: 800, color: 'var(--accent)' }}>
                      {card.relation_label}
                    </div>
                    <h3 style={{ margin: '2px 0' }}>{card.patient.display_name}</h3>
                    <div style={{ fontSize: '0.84rem', color: 'var(--text-muted)' }}>
                      {card.patient.phone || card.patient.email}
                    </div>
                  </div>
                  <span
                    className={`badge ${
                      card.today_overdue > 0
                        ? 'badge-danger'
                        : card.adherence_pct === 100
                        ? 'badge-success'
                        : 'badge-accent'
                    }`}
                  >
                    {card.today_taken}/{card.today_total} ({card.adherence_pct}%)
                  </span>
                </div>

                <div style={{ marginTop: 10, fontSize: '0.9rem', fontWeight: 600 }}>
                  {card.today_overdue > 0 ? (
                    <span style={{ color: 'var(--danger)' }}>
                      ⚠️ {card.today_overdue} prise(s) en retard !
                    </span>
                  ) : card.next_dose_time ? (
                    <span>
                      🕒 Prochaine prise : <strong>{card.next_dose_time}</strong> ({card.next_dose_name})
                    </span>
                  ) : (
                    <span style={{ color: 'var(--success)' }}>✅ Journée terminée</span>
                  )}
                </div>

                <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 14 }}>
                  <button
                    className="btn btn-sm btn-primary"
                    onClick={() => onSelectPatient(card.patient.id, 'today')}
                  >
                    <Calendar size={15} />
                    {t(lang, 'viewSchedule')}
                  </button>
                  {card.can_edit && (
                    <button
                      className="btn btn-sm"
                      onClick={() => onSelectPatient(card.patient.id, 'meds')}
                    >
                      <Pill size={15} />
                      {t(lang, 'manageMeds')}
                    </button>
                  )}
                  <button
                    className="btn btn-sm btn-soft"
                    onClick={() => openNeuroReport(card.patient.id)}
                  >
                    <FileText size={15} />
                    {t(lang, 'neuroReport')}
                  </button>
                  {card.patient.phone && (
                    <a href={`tel:${card.patient.phone}`} className="btn btn-sm btn-success">
                      <PhoneCall size={15} />
                      {t(lang, 'callNow')}
                    </a>
                  )}
                  <button
                    className="btn btn-sm"
                    onClick={async () => {
                      try {
                        const res = await apiFetch<{ code: string; patient_name: string }>(
                          '/api/auth/quick-code',
                          {
                            method: 'POST',
                            body: JSON.stringify({ patient_id: card.patient.id }),
                          },
                        );
                        setGeneratedCode({ code: res.code, name: res.patient_name });
                      } catch (err: any) {
                        onToast(err.message);
                      }
                    }}
                  >
                    <KeyRound size={15} />
                    Code téléphone
                  </button>
                  <button
                    className="btn btn-sm btn-soft"
                    onClick={() => handleSharePatientLink(card.patient.id)}
                  >
                    <Share2 size={15} />
                    Partager lien proche
                  </button>
                  <button
                    className="btn btn-sm btn-soft"
                    onClick={() => {
                      setAiChatPatient({ id: card.patient.id, name: card.patient.display_name });
                      setAiQuestion('');
                      setAiAnswer('');
                    }}
                  >
                    <Sparkles size={15} />
                    Assistant IA
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        {/* Follow new patient by Invite Code */}
        <form
          onSubmit={handleFollowByCode}
          style={{
            background: 'var(--bg-surface)',
            padding: 16,
            borderRadius: 16,
            display: 'flex',
            gap: 10,
            flexWrap: 'wrap',
            alignItems: 'flex-end',
            marginBottom: 14,
          }}
        >
          <div style={{ flex: '1 1 180px' }}>
            <label style={{ fontSize: '0.85rem', fontWeight: 700, display: 'block', marginBottom: 4 }}>
              {t(lang, 'careFollowByCode')}
            </label>
            <input
              className="input"
              placeholder={t(lang, 'inviteCodePlaceholder')}
              value={followCode}
              onChange={(e) => setFollowCode(e.target.value.toUpperCase())}
            />
          </div>
          <div style={{ flex: '1 1 160px' }}>
            <label style={{ fontSize: '0.85rem', fontWeight: 700, display: 'block', marginBottom: 4 }}>
              {t(lang, 'relationPlaceholder')}
            </label>
            <input
              className="input"
              value={followRelation}
              onChange={(e) => setFollowRelation(e.target.value)}
            />
          </div>
          <button className="btn btn-primary" type="submit" disabled={busy}>
            <UserPlus size={18} />
            {t(lang, 'btnFollow')}
          </button>
        </form>

        {/* Create Senior Profile & Generate 6-digit Pairing Code */}
        <form
          onSubmit={async (e) => {
            e.preventDefault();
            if (!newSeniorName.trim()) return;
            setBusy(true);
            try {
              const res = await apiFetch<{ code: string; patient_name: string }>(
                '/api/auth/quick-code',
                {
                  method: 'POST',
                  body: JSON.stringify({
                    new_patient_name: newSeniorName.trim(),
                    new_patient_phone: newSeniorPhone.trim(),
                    new_patient_language: newSeniorLang,
                    relation_label: newSeniorName.trim(),
                  }),
                },
              );
              setGeneratedCode({ code: res.code, name: res.patient_name });
              setNewSeniorName('');
              setNewSeniorPhone('');
              await onRefresh();
            } catch (err: any) {
              onToast(err.message);
            } finally {
              setBusy(false);
            }
          }}
          style={{
            background: 'var(--bg-surface)',
            padding: 16,
            borderRadius: 16,
            border: '1.5px dashed var(--accent)',
          }}
        >
          <div style={{ fontWeight: 800, marginBottom: 10, display: 'flex', alignItems: 'center', gap: 8 }}>
            <KeyRound size={18} color="var(--accent)" />
            Connecter le téléphone d’un proche (sans mot de passe — code à 6 chiffres)
          </div>
          <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap', alignItems: 'flex-end' }}>
            <div style={{ flex: '1 1 160px' }}>
              <label style={{ fontSize: '0.82rem', fontWeight: 700, display: 'block', marginBottom: 4 }}>
                Prénom / Nom (ex: Papa)
              </label>
              <input
                className="input"
                placeholder="Papa"
                value={newSeniorName}
                onChange={(e) => setNewSeniorName(e.target.value)}
              />
            </div>
            <div style={{ flex: '1 1 160px' }}>
              <label style={{ fontSize: '0.82rem', fontWeight: 700, display: 'block', marginBottom: 4 }}>
                Téléphone (pour l’appel direct)
              </label>
              <input
                className="input"
                placeholder="+216 XX XXX XXX"
                value={newSeniorPhone}
                onChange={(e) => setNewSeniorPhone(e.target.value)}
              />
            </div>
            <div style={{ flex: '0 1 120px' }}>
              <label style={{ fontSize: '0.82rem', fontWeight: 700, display: 'block', marginBottom: 4 }}>
                Langue
              </label>
              <select
                value={newSeniorLang}
                onChange={(e) => setNewSeniorLang(e.target.value as Lang)}
              >
                <option value="fr">Français</option>
                <option value="ar">العربية</option>
              </select>
            </div>
            <button className="btn btn-success" type="submit" disabled={busy}>
              <KeyRound size={18} />
              Créer & Générer le code
            </button>
          </div>

          {generatedCode && (
            <div
              style={{
                marginTop: 14,
                padding: 14,
                borderRadius: 14,
                background: 'var(--bg-elevated)',
                border: '2px solid var(--success)',
                textAlign: 'center',
              }}
            >
              <div style={{ fontWeight: 700, marginBottom: 6 }}>
                Code à saisir sur le téléphone de <strong>{generatedCode.name}</strong> (onglet « 🔑 Code rapide Senior ») :
              </div>
              <div className="invite-code-box">{generatedCode.code}</div>
            </div>
          )}
        </form>
      </div>

      {/* 3. MY CAREGIVERS (WHO FOLLOWS MY MEDICATIONS) */}
      <div className="card">
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 10, marginBottom: 14 }}>
          <h2 style={{ margin: 0, display: 'flex', alignItems: 'center', gap: 10 }}>
            <Bell size={24} color="var(--success)" />
            {t(lang, 'careMyCaregiversTitle')}
          </h2>
          <button
            className="btn btn-primary"
            onClick={() => handleSharePatientLink()}
          >
            <Share2 size={18} />
            Partager le lien d’invitation proche
          </button>
        </div>

        {sharedLink && (
          <div
            style={{
              marginBottom: 18,
              padding: 14,
              borderRadius: 14,
              background: 'var(--bg-surface)',
              border: '2px solid var(--accent)',
            }}
          >
            <div style={{ fontWeight: 800, marginBottom: 6 }}>
              🔗 Lien d’invitation pour <strong>{sharedLink.name}</strong> (toute personne qui clique devient proche) :
            </div>
            <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'center' }}>
              <input
                className="input"
                readOnly
                value={sharedLink.url}
                onClick={(e) => (e.target as HTMLInputElement).select()}
                style={{ flex: '1 1 260px', fontSize: '0.88rem' }}
              />
              <button
                className="btn btn-sm btn-soft"
                onClick={() => {
                  navigator.clipboard?.writeText(sharedLink.url).catch(() => {});
                  onToast('Lien copié !');
                }}
              >
                <Copy size={16} /> Copier
              </button>
              <button
                className="btn btn-sm"
                title="Générer un nouveau lien (révoque l'ancien)"
                onClick={() => handleSharePatientLink(sharedLink.patientId, true)}
              >
                <RefreshCw size={16} /> Renouveler
              </button>
            </div>
          </div>
        )}

        <div className="grid-2" style={{ marginBottom: 18 }}>
          <div>
            <div style={{ fontWeight: 700, marginBottom: 8, color: 'var(--text-secondary)' }}>
              {t(lang, 'myInviteCode')}
            </div>
            <div style={{ display: 'flex', gap: 10, alignItems: 'center' }}>
              <div className="invite-code-box" style={{ flex: 1 }}>
                {care?.my_invite_code || '—'}
              </div>
              <button className="btn btn-soft" onClick={handleCopyCode}>
                {copied ? <Check size={18} /> : <Copy size={18} />}
                {copied ? t(lang, 'copied') : t(lang, 'copyCode')}
              </button>
            </div>
          </div>

          <form onSubmit={handleInviteCaregiver}>
            <div style={{ fontWeight: 700, marginBottom: 8, color: 'var(--text-secondary)' }}>
              {t(lang, 'inviteByEmail')}
            </div>
            <div style={{ display: 'flex', gap: 8, marginBottom: 8 }}>
              <input
                className="input"
                type="email"
                placeholder={t(lang, 'emailPlaceholder')}
                value={inviteEmail}
                onChange={(e) => setInviteEmail(e.target.value)}
              />
              <input
                className="input"
                style={{ maxWidth: 140 }}
                placeholder="Lien"
                value={inviteRelation}
                onChange={(e) => setInviteRelation(e.target.value)}
              />
            </div>
            <div style={{ display: 'flex', gap: 14, flexWrap: 'wrap', alignItems: 'center', marginBottom: 10 }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: '0.88rem', fontWeight: 700 }}>
                <input
                  type="checkbox"
                  checked={inviteCanEdit}
                  onChange={(e) => setInviteCanEdit(e.target.checked)}
                />
                {t(lang, 'canEditLabel')}
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: '0.88rem', fontWeight: 700 }}>
                <input
                  type="checkbox"
                  checked={inviteAlerts}
                  onChange={(e) => setInviteAlerts(e.target.checked)}
                />
                {t(lang, 'alertsEnabledLabel')}
              </label>
            </div>
            <button className="btn btn-primary" type="submit" disabled={busy}>
              <UserPlus size={18} />
              {t(lang, 'btnInvite')}
            </button>
          </form>
        </div>

        {care && care.caregivers.length > 0 && (
          <div className="table-wrap">
            <table className="data-table">
              <thead>
                <tr>
                  <th>Proche</th>
                  <th>Lien</th>
                  <th>Statut</th>
                  <th>Édition</th>
                  <th>Alertes</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {care.caregivers.map((cg) => (
                  <tr key={cg.id}>
                    <td>
                      <strong>{cg.caregiver_name}</strong>
                      <div style={{ fontSize: '0.8rem', color: 'var(--text-muted)' }}>
                        {cg.caregiver_email}
                      </div>
                    </td>
                    <td>{cg.relation_label}</td>
                    <td>
                      <span className={`badge ${cg.status === 'active' ? 'badge-success' : 'badge-warning'}`}>
                        {cg.status === 'active' ? 'Actif' : 'En attente SSO'}
                      </span>
                    </td>
                    <td>
                      <input
                        type="checkbox"
                        checked={cg.can_edit}
                        onChange={(e) => handleToggleLink(cg.id, { can_edit: e.target.checked })}
                      />
                    </td>
                    <td>
                      <input
                        type="checkbox"
                        checked={cg.alert_enabled}
                        onChange={(e) => handleToggleLink(cg.id, { alert_enabled: e.target.checked })}
                      />
                    </td>
                    <td>
                      <button className="btn btn-sm btn-ghost" onClick={() => handleDeleteLink(cg.id)}>
                        <Trash2 size={16} color="var(--danger)" />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {/* Printable Neurologist Adherence Report Modal */}
      {report && (
        <div className="modal-backdrop" onClick={() => setReport(null)}>
          <div className="modal-card" style={{ maxWidth: 820 }} onClick={(e) => e.stopPropagation()}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 14 }}>
              <div>
                <h2 style={{ margin: 0 }}>🩺 {t(lang, 'neuroReport')} — {report.patient.display_name}</h2>
                <div style={{ fontSize: '0.88rem', color: 'var(--text-muted)' }}>
                  Derniers {report.days} jours · Fuseau {report.patient.timezone}
                </div>
              </div>
              <div className="no-print" style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                <button
                  className="btn btn-soft btn-sm"
                  disabled={aiInsightsLoading}
                  onClick={async () => {
                    setAiInsightsLoading(true);
                    setAiInsights('');
                    try {
                      const res = await apiFetch<{ analysis: string }>(
                        `/api/patients/${report.patient.id}/ai-insights`,
                        {
                          method: 'POST',
                          body: JSON.stringify({ lang }),
                        },
                      );
                      setAiInsights(res.analysis);
                    } catch (err: any) {
                      onToast(err.message);
                    } finally {
                      setAiInsightsLoading(false);
                    }
                  }}
                >
                  <Sparkles size={16} />
                  {aiInsightsLoading ? 'Analyse IA…' : 'Analyser avec l’IA'}
                </button>
                <button className="btn btn-primary btn-sm" onClick={() => window.print()}>
                  <Printer size={16} />
                  {t(lang, 'printReport')}
                </button>
                <button
                  className="btn btn-sm btn-ghost"
                  onClick={() => {
                    setReport(null);
                    setAiInsights('');
                  }}
                >
                  <X size={20} />
                </button>
              </div>
            </div>

            {aiInsights && (
              <div
                className="card"
                style={{
                  marginBottom: 16,
                  background: 'var(--accent-soft)',
                  borderColor: 'var(--accent)',
                  whiteSpace: 'pre-wrap',
                }}
              >
                <div style={{ fontWeight: 800, marginBottom: 6, display: 'flex', alignItems: 'center', gap: 8 }}>
                  <Sparkles size={18} color="var(--accent)" />
                  Synthèse IA (Neurologue & Famille)
                </div>
                <div style={{ fontSize: '0.94rem' }}>{aiInsights}</div>
              </div>
            )}

            <div className="grid-3" style={{ marginBottom: 16 }}>
              <div className="card" style={{ padding: 14 }}>
                <div style={{ fontSize: '0.82rem', color: 'var(--text-muted)', fontWeight: 700 }}>
                  {t(lang, 'onTimeRate')}
                </div>
                <div style={{ fontSize: '1.8rem', fontWeight: 900, color: 'var(--success)' }}>
                  {report.on_time_pct}%
                </div>
              </div>
              <div className="card" style={{ padding: 14 }}>
                <div style={{ fontSize: '0.82rem', color: 'var(--text-muted)', fontWeight: 700 }}>
                  {t(lang, 'avgDelay')}
                </div>
                <div style={{ fontSize: '1.8rem', fontWeight: 900, color: 'var(--accent)' }}>
                  {report.avg_delay_minutes > 0 ? `+${report.avg_delay_minutes}` : report.avg_delay_minutes} min
                </div>
              </div>
              <div className="card" style={{ padding: 14 }}>
                <div style={{ fontSize: '0.82rem', color: 'var(--text-muted)', fontWeight: 700 }}>
                  {t(lang, 'takenLastDays')}
                </div>
                <div style={{ fontSize: '1.8rem', fontWeight: 900 }}>{report.taken_count}</div>
              </div>
            </div>

            <div className="table-wrap">
              <table className="data-table">
                <thead>
                  <tr>
                    <th>Date</th>
                    <th>Prévu</th>
                    <th>Médicament</th>
                    <th>Statut</th>
                    <th>Décalage</th>
                    <th>Confirmé par</th>
                  </tr>
                </thead>
                <tbody>
                  {report.logs.map((l) => (
                    <tr key={l.id}>
                      <td>{l.scheduled_date}</td>
                      <td style={{ fontWeight: 800 }}>{l.scheduled_time}</td>
                      <td>
                        <strong>{l.medication_name}</strong> ({l.dosage_label})
                      </td>
                      <td>
                        <span className={`badge ${l.status === 'taken' ? 'badge-success' : 'badge-neutral'}`}>
                          {l.status === 'taken' ? t(lang, 'statusTaken') : t(lang, 'statusSkipped')}
                        </span>
                      </td>
                      <td>
                        {l.delay_minutes !== null
                          ? `${l.delay_minutes > 0 ? '+' : ''}${l.delay_minutes} min`
                          : '—'}
                      </td>
                      <td>{l.confirmed_by_name || '—'}</td>
                    </tr>
                  ))}
                  {report.logs.length === 0 && (
                    <tr>
                      <td colSpan={6} style={{ textAlign: 'center', color: 'var(--text-muted)' }}>
                        Aucune prise enregistrée sur cette période.
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>

            {report.symptoms && report.symptoms.length > 0 && (
              <div style={{ marginTop: 18 }}>
                <h3 style={{ margin: '0 0 8px' }}>🩺 Journal Parkinson (ON / OFF / Tremblements)</h3>
                <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                  {report.symptoms.slice(0, 15).map((s) => (
                    <span
                      key={s.id}
                      className={`badge ${
                        s.state === 'good'
                          ? 'badge-success'
                          : s.state === 'off'
                          ? 'badge-danger'
                          : 'badge-warning'
                      }`}
                    >
                      {s.state === 'good' ? '😊 Bien (ON)' : s.state === 'off' ? '🥶 Bloqué (OFF)' : '🫨 Tremblements'}
                      {' · '}
                      {new Date(s.created_at).toLocaleString([], {
                        day: '2-digit',
                        month: '2-digit',
                        hour: '2-digit',
                        minute: '2-digit',
                      })}
                    </span>
                  ))}
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* AI Q&A Assistant Modal */}
      {aiChatPatient && (
        <div className="modal-backdrop" onClick={() => setAiChatPatient(null)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 12 }}>
              <h2 style={{ margin: 0, display: 'flex', alignItems: 'center', gap: 8 }}>
                <Sparkles size={22} color="var(--accent)" />
                Assistant IA — {aiChatPatient.name}
              </h2>
              <button className="btn btn-sm btn-ghost" onClick={() => setAiChatPatient(null)}>
                <X size={20} />
              </button>
            </div>

            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', marginBottom: 12 }}>
              {[
                'Quand prendre les médicaments par rapport aux repas ?',
                'Que faire si une dose a 30 min de retard ?',
                'Résume le planning d’aujourd’hui simplement',
              ].map((q) => (
                <button
                  key={q}
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setAiQuestion(q)}
                >
                  {q}
                </button>
              ))}
            </div>

            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (!aiQuestion.trim()) return;
                setAiAskLoading(true);
                setAiAnswer('');
                try {
                  const res = await apiFetch<{ answer: string }>(
                    `/api/patients/${aiChatPatient.id}/ai-ask`,
                    {
                      method: 'POST',
                      body: JSON.stringify({ question: aiQuestion.trim(), lang }),
                    },
                  );
                  setAiAnswer(res.answer);
                } catch (err: any) {
                  onToast(err.message);
                } finally {
                  setAiAskLoading(false);
                }
              }}
            >
              <div className="field">
                <textarea
                  rows={3}
                  placeholder="Posez une question sur les horaires, repas, retards…"
                  value={aiQuestion}
                  onChange={(e) => setAiQuestion(e.target.value)}
                />
              </div>
              <button className="btn btn-primary" type="submit" disabled={aiAskLoading}>
                <MessageCircle size={18} />
                {aiAskLoading ? 'Réflexion IA…' : 'Demander à l’IA'}
              </button>
            </form>

            {aiAnswer && (
              <div
                style={{
                  marginTop: 14,
                  padding: 14,
                  borderRadius: 14,
                  background: 'var(--bg-surface)',
                  whiteSpace: 'pre-wrap',
                  fontSize: '0.95rem',
                }}
              >
                {aiAnswer}
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
