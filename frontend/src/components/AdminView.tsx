import React, { useEffect, useState } from 'react';
import {
  Calendar,
  KeyRound,
  Pill,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Users,
} from 'lucide-react';
import { apiFetch } from '../api';
import { Lang } from '../types';

interface Props {
  lang: Lang;
  onInspectPatient: (patientId: number, tab: 'today' | 'meds') => void;
  onToast: (msg: string) => void;
}

export const AdminView: React.FC<Props> = ({ onInspectPatient, onToast }) => {
  const [overview, setOverview] = useState<any>(null);
  const [ssoData, setSsoData] = useState<any>(null);
  const [clientId, setClientId] = useState('');
  const [clientSecret, setClientSecret] = useState('');
  const [syncClientId, setSyncClientId] = useState('');
  const [syncClientSecret, setSyncClientSecret] = useState('');
  const [aiTestReply, setAiTestReply] = useState('');
  const [busy, setBusy] = useState(false);

  const loadAll = async () => {
    try {
      const [ov, sso] = await Promise.all([
        apiFetch<any>('/api/admin/overview'),
        apiFetch<any>('/api/admin/sso'),
      ]);
      setOverview(ov);
      setSsoData(sso);
      const ouss = (sso.providers || []).find((p: any) => p.slug === 'oussamma');
      if (ouss) {
        setClientId(ouss.client_id || '');
      }
      setSyncClientId(sso.sync_client_id || '');
    } catch (err: any) {
      onToast(err.message);
    }
  };

  useEffect(() => {
    loadAll();
  }, []);

  const handleSaveOidc = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await apiFetch('/api/admin/sso', {
        method: 'POST',
        body: JSON.stringify({
          slug: 'oussamma',
          name: 'oussamma.tn',
          provider_type: 'oussamma',
          issuer_url: 'https://oussamma.tn',
          authorize_url: 'https://oussamma.tn/oauth/authorize',
          token_url: 'https://oussamma.tn/oauth/token',
          userinfo_url: 'https://oussamma.tn/oauth/userinfo',
          client_id: clientId,
          client_secret: clientSecret,
          scopes: 'openid profile email roles',
          is_primary: true,
          is_active: true,
        }),
      });
      setClientSecret('');
      await loadAll();
      onToast('Client SSO oussamma.tn enregistré !');
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setBusy(false);
    }
  };

  const handleSaveSync = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await apiFetch('/api/admin/sync-client', {
        method: 'PUT',
        body: JSON.stringify({
          sync_client_id: syncClientId,
          sync_client_secret: syncClientSecret,
        }),
      });
      setSyncClientSecret('');
      await loadAll();
      onToast('Client de synchronisation IA & Thème mis à jour !');
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setBusy(false);
    }
  };

  const handleForceSync = async () => {
    setBusy(true);
    try {
      await apiFetch('/api/admin/ecosystem-sync', { method: 'POST' });
      await loadAll();
      onToast('Synchronisation oussamma.tn effectuée !');
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setBusy(false);
    }
  };

  const handleTestAi = async () => {
    setBusy(true);
    setAiTestReply('');
    try {
      const res = await apiFetch<{ reply: string; provider: string; model: string }>(
        '/api/admin/ai/test',
        { method: 'POST' },
      );
      setAiTestReply(`✅ [${res.provider} / ${res.model}] ${res.reply}`);
    } catch (err: any) {
      setAiTestReply(`❌ ${err.message}`);
    } finally {
      setBusy(false);
    }
  };

  if (!overview) {
    return <div className="card">Chargement du panneau Super-Admin…</div>;
  }

  return (
    <div>
      {/* Global KPIs */}
      <div className="grid-3" style={{ marginBottom: 18 }}>
        <div className="card">
          <div style={{ fontSize: '0.85rem', color: 'var(--text-muted)', fontWeight: 700 }}>
            Comptes (Patients & Aidants)
          </div>
          <div style={{ fontSize: '2rem', fontWeight: 900 }}>{overview.stats.total_users}</div>
        </div>
        <div className="card">
          <div style={{ fontSize: '0.85rem', color: 'var(--text-muted)', fontWeight: 700 }}>
            Médicaments actifs · Prises aujourd’hui
          </div>
          <div style={{ fontSize: '2rem', fontWeight: 900, color: 'var(--accent)' }}>
            {overview.stats.total_active_medications} · {overview.stats.total_doses_today}
          </div>
        </div>
        <div className="card">
          <div style={{ fontSize: '0.85rem', color: 'var(--text-muted)', fontWeight: 700 }}>
            Alertes de retard actives
          </div>
          <div
            style={{
              fontSize: '2rem',
              fontWeight: 900,
              color: overview.stats.active_alerts_count > 0 ? 'var(--danger)' : 'var(--success)',
            }}
          >
            {overview.stats.active_alerts_count}
          </div>
        </div>
      </div>

      {/* ALL Users / Patients Overview */}
      <div className="card" style={{ marginBottom: 18 }}>
        <h2 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 10 }}>
          <Users size={22} color="var(--accent)" />
          Vue globale Super-Admin — Tous les comptes & suivis
        </h2>
        <div className="table-wrap">
          <table className="data-table">
            <thead>
              <tr>
                <th>Utilisateur</th>
                <th>Code Invite</th>
                <th>Meds</th>
                <th>Aujourd’hui</th>
                <th>Retards</th>
                <th>Actions</th>
              </tr>
            </thead>
            <tbody>
              {(overview.users || []).map((u: any) => (
                <tr key={u.id}>
                  <td>
                    <strong>{u.display_name}</strong>
                    <div style={{ fontSize: '0.8rem', color: 'var(--text-muted)' }}>
                      {u.email} {u.phone ? `· ${u.phone}` : ''}
                    </div>
                  </td>
                  <td>
                    <code>{u.invite_code}</code>
                  </td>
                  <td>{u.active_meds_count}</td>
                  <td>
                    <span className="badge badge-accent">
                      {u.today_taken}/{u.today_total} ({u.adherence_pct}%)
                    </span>
                  </td>
                  <td>
                    {u.today_overdue > 0 ? (
                      <span className="badge badge-danger">⚠️ {u.today_overdue}</span>
                    ) : (
                      <span className="badge badge-success">OK</span>
                    )}
                  </td>
                  <td>
                    <div style={{ display: 'flex', gap: 6 }}>
                      <button
                        className="btn btn-sm btn-primary"
                        onClick={() => onInspectPatient(u.id, 'today')}
                      >
                        <Calendar size={14} /> Planning
                      </button>
                      <button
                        className="btn btn-sm"
                        onClick={() => onInspectPatient(u.id, 'meds')}
                      >
                        <Pill size={14} /> Meds
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>

      {/* SSO & Ecosystem AI Sync */}
      <div className="grid-2">
        <div className="card">
          <h3 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 8 }}>
            <KeyRound size={20} color="var(--accent)" />
            SSO Principal — oussamma.tn (OIDC + PKCE)
          </h3>
          {ssoData?.redirect_uri_oussamma && (
            <div
              style={{
                background: 'var(--bg-surface)',
                padding: 10,
                borderRadius: 10,
                fontSize: '0.84rem',
                marginBottom: 14,
                wordBreak: 'break-all',
              }}
            >
              <strong>URI de redirection à enregistrer sur oussamma.tn :</strong>
              <br />
              <code>{ssoData.redirect_uri_oussamma}</code>
            </div>
          )}
          <form onSubmit={handleSaveOidc}>
            <div className="field">
              <label>Client ID (login multi-rôles)</label>
              <input
                className="input"
                value={clientId}
                onChange={(e) => setClientId(e.target.value)}
              />
            </div>
            <div className="field">
              <label>Client Secret (laisser vide pour conserver)</label>
              <input
                className="input"
                type="password"
                value={clientSecret}
                onChange={(e) => setClientSecret(e.target.value)}
              />
            </div>
            <button className="btn btn-primary" type="submit" disabled={busy}>
              <ShieldCheck size={18} /> Enregistrer SSO
            </button>
          </form>
        </div>

        <div className="card">
          <h3 style={{ marginTop: 0, display: 'flex', alignItems: 'center', gap: 8 }}>
            <Sparkles size={20} color="var(--accent)" />
            Synchronisation Thème & Config IA (V2)
          </h3>
          <div style={{ fontSize: '0.86rem', color: 'var(--text-secondary)', marginBottom: 12 }}>
            Source : <strong>{ssoData?.ecosystem?.source || '—'}</strong>
            <br />
            Thème actif : <code>{ssoData?.ecosystem?.design?.theme || '—'}</code>
            <br />
            IA synchronisée :{' '}
            {ssoData?.ecosystem?.ai_enabled ? (
              <span className="badge badge-success">
                {ssoData.ecosystem.ai_provider} · {ssoData.ecosystem.ai_model}
              </span>
            ) : (
              <span className="badge badge-warning">Non synchronisée (ajoutez client Super-Admin)</span>
            )}
          </div>

          <form onSubmit={handleSaveSync} style={{ marginBottom: 12 }}>
            <div className="field">
              <label>Client ID Sync (rôle strict super-admin sur oussamma.tn)</label>
              <input
                className="input"
                value={syncClientId}
                onChange={(e) => setSyncClientId(e.target.value)}
              />
            </div>
            <div className="field">
              <label>Client Secret Sync</label>
              <input
                className="input"
                type="password"
                placeholder={ssoData?.sync_client_secret_configured ? '•••••••• (configuré)' : ''}
                value={syncClientSecret}
                onChange={(e) => setSyncClientSecret(e.target.value)}
              />
            </div>
            <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
              <button className="btn btn-primary" type="submit" disabled={busy}>
                Enregistrer Sync
              </button>
              <button type="button" className="btn" onClick={handleForceSync} disabled={busy}>
                <RefreshCw size={16} /> Resynchroniser
              </button>
              <button type="button" className="btn btn-soft" onClick={handleTestAi} disabled={busy}>
                <Sparkles size={16} /> Tester IA SSO
              </button>
            </div>
          </form>

          {aiTestReply && (
            <div
              style={{
                padding: 12,
                borderRadius: 12,
                background: 'var(--bg-surface)',
                fontSize: '0.9rem',
                fontWeight: 600,
              }}
            >
              {aiTestReply}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
