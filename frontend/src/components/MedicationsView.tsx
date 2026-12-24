import React, { useState } from 'react';
import {
  Camera,
  Clock,
  Edit3,
  Plus,
  PlusCircle,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import { apiFetch, compressImageFile } from '../api';
import { formatUnit, t } from '../i18n';
import { Lang, Medication, MedicationInput } from '../types';
import { PillAvatar } from './PillAvatar';

interface Props {
  patientId: number;
  patientName: string;
  canEdit: boolean;
  medications: Medication[];
  lang: Lang;
  onChanged: () => Promise<void>;
  onZoomPhoto: (url: string, caption: string) => void;
  onToast: (msg: string) => void;
}

const COLOR_PRESETS = [
  '#2563eb',
  '#16a34a',
  '#dc2626',
  '#d97706',
  '#7c3aed',
  '#0891b2',
  '#db2777',
  '#0f766e',
];

const EMPTY_FORM: MedicationInput = {
  name: '',
  dosage_label: '',
  quantity: 1,
  unit: 'comprimé',
  instructions: '',
  color_tag: '#2563eb',
  pill_shape: 'round',
  schedule_times: ['08:00', '12:00', '16:00', '20:00'],
  days_of_week: [1, 2, 3, 4, 5, 6, 7],
  grace_minutes: 15,
  active: true,
  stock_remaining: null,
  notes: '',
};

export const MedicationsView: React.FC<Props> = ({
  patientId,
  patientName,
  canEdit,
  medications,
  lang,
  onChanged,
  onZoomPhoto,
  onToast,
}) => {
  const [modalOpen, setModalOpen] = useState(false);
  const [editingMed, setEditingMed] = useState<Medication | null>(null);
  const [form, setForm] = useState<MedicationInput>(EMPTY_FORM);
  const [photoFile, setPhotoFile] = useState<File | null>(null);
  const [photoPreview, setPhotoPreview] = useState<string>('');
  const [newTime, setNewTime] = useState('08:00');
  const [saving, setSaving] = useState(false);

  // Parkinson interval helper
  const [pkStart, setPkStart] = useState('07:00');
  const [pkIntervalMin, setPkIntervalMin] = useState(210); // 3h30 default
  const [pkCount, setPkCount] = useState(5);

  // AI Prescription / Box Scanner
  const [scanModalOpen, setScanModalOpen] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [scanNotes, setScanNotes] = useState('');
  const [scannedMeds, setScannedMeds] = useState<any[]>([]);

  const handleScanFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    setScanning(true);
    setScanNotes('');
    setScannedMeds([]);
    try {
      const compressed = await compressImageFile(file);
      const b64: string = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ''));
        reader.onerror = reject;
        reader.readAsDataURL(compressed);
      });
      const res = await apiFetch<{ result: { medications?: any[]; notes?: string } }>(
        '/api/ai/scan-prescription',
        {
          method: 'POST',
          body: JSON.stringify({
            image_base64: b64,
            mime_type: 'image/jpeg',
            lang,
          }),
        },
      );
      const meds = Array.isArray(res.result?.medications) ? res.result.medications : [];
      setScannedMeds(meds);
      setScanNotes(res.result?.notes || '');
      if (meds.length === 0) {
        onToast('Aucun médicament détecté sur cette photo.');
      }
    } catch (err: any) {
      onToast(err.message || 'Erreur lors de l’analyse IA');
    } finally {
      setScanning(false);
    }
  };

  const handleImportScanned = async (items: any[]) => {
    if (items.length === 0) return;
    setSaving(true);
    try {
      for (const m of items) {
        const times = Array.isArray(m.schedule_times) && m.schedule_times.length > 0
          ? m.schedule_times
          : ['08:00'];
        await apiFetch(`/api/patients/${patientId}/medications`, {
          method: 'POST',
          body: JSON.stringify({
            name: String(m.name || 'Médicament').trim(),
            dosage_label: String(m.dosage_label || '1 comprimé'),
            quantity: Number(m.quantity) || 1,
            unit: String(m.unit || 'comprimé'),
            instructions: String(m.instructions || ''),
            color_tag: '#2563eb',
            pill_shape: 'round',
            schedule_times: times,
            days_of_week: [1, 2, 3, 4, 5, 6, 7],
            grace_minutes: Number(m.grace_minutes) || 15,
            active: true,
            stock_remaining: null,
            notes: 'Ajouté via Scan IA',
          }),
        });
      }
      setScanModalOpen(false);
      setScannedMeds([]);
      await onChanged();
      onToast(`✅ ${items.length} médicament(s) ajouté(s) par l’IA !`);
    } catch (err: any) {
      onToast(err.message);
    } finally {
      setSaving(false);
    }
  };

  const openNew = () => {
    setEditingMed(null);
    setForm({ ...EMPTY_FORM, schedule_times: ['08:00', '12:00', '16:00', '20:00'] });
    setPhotoFile(null);
    setPhotoPreview('');
    setModalOpen(true);
  };

  const openEdit = (med: Medication) => {
    setEditingMed(med);
    setForm({
      name: med.name,
      dosage_label: med.dosage_label,
      quantity: med.quantity,
      unit: med.unit,
      instructions: med.instructions,
      color_tag: med.color_tag,
      pill_shape: med.pill_shape,
      schedule_times: [...med.schedule_times],
      days_of_week: [...med.days_of_week],
      grace_minutes: med.grace_minutes,
      active: med.active,
      stock_remaining: med.stock_remaining,
      notes: med.notes,
    });
    setPhotoFile(null);
    setPhotoPreview(med.photo_url);
    setModalOpen(true);
  };

  const addTimeChip = () => {
    if (!newTime || form.schedule_times.includes(newTime)) return;
    const next = [...form.schedule_times, newTime].sort();
    setForm({ ...form, schedule_times: next });
  };

  const removeTimeChip = (timeStr: string) => {
    setForm({
      ...form,
      schedule_times: form.schedule_times.filter((x) => x !== timeStr),
    });
  };

  const generateParkinsonTimes = () => {
    const [sh, sm] = pkStart.split(':').map(Number);
    if (isNaN(sh) || isNaN(sm)) return;
    const times: string[] = [];
    let totalMin = sh * 60 + sm;
    for (let i = 0; i < pkCount; i++) {
      if (totalMin >= 24 * 60) break;
      const hh = Math.floor(totalMin / 60)
        .toString()
        .padStart(2, '0');
      const mm = (totalMin % 60).toString().padStart(2, '0');
      times.push(`${hh}:${mm}`);
      totalMin += pkIntervalMin;
    }
    if (times.length > 0) {
      setForm({ ...form, schedule_times: times });
    }
  };

  const handlePhotoSelect = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    setPhotoFile(file);
    setPhotoPreview(URL.createObjectURL(file));
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!form.name.trim() || form.schedule_times.length === 0) return;
    setSaving(true);
    try {
      let saved: Medication;
      if (editingMed) {
        saved = await apiFetch<Medication>(`/api/medications/${editingMed.id}`, {
          method: 'PUT',
          body: JSON.stringify(form),
        });
      } else {
        saved = await apiFetch<Medication>(`/api/patients/${patientId}/medications`, {
          method: 'POST',
          body: JSON.stringify(form),
        });
      }

      if (photoFile) {
        const compressed = await compressImageFile(photoFile);
        const fd = new FormData();
        fd.append('photo', compressed, 'medication.jpg');
        await apiFetch(`/api/medications/${saved.id}/photo`, {
          method: 'POST',
          body: fd,
        });
      }

      setModalOpen(false);
      await onChanged();
      onToast(
        lang === 'ar' ? 'تم حفظ الدواء وتحديث المواعيد بنجاح' : 'Médicament enregistré et planning mis à jour !',
      );
    } catch (err: any) {
      onToast(err.message || 'Erreur lors de l’enregistrement');
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (med: Medication) => {
    if (!window.confirm(`Supprimer ${med.name} ?`)) return;
    try {
      await apiFetch(`/api/medications/${med.id}`, { method: 'DELETE' });
      await onChanged();
      onToast(`${med.name} supprimé.`);
    } catch (err: any) {
      onToast(err.message);
    }
  };

  return (
    <div>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
          marginBottom: 16,
          flexWrap: 'wrap',
        }}
      >
        <div>
          <h2 style={{ margin: 0 }}>
            💊 {t(lang, 'tabMeds')} — {patientName}
          </h2>
          <div style={{ color: 'var(--text-muted)', fontSize: '0.92rem' }}>
            {medications.length}{' '}
            {lang === 'ar' ? 'أدوية مسجلة' : 'médicament(s) configuré(s)'}
          </div>
        </div>
        {canEdit && (
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <button
              className="btn btn-soft"
              onClick={() => {
                setScannedMeds([]);
                setScanNotes('');
                setScanModalOpen(true);
              }}
            >
              <Sparkles size={18} />
              {lang === 'ar' ? 'مسح وصفة طبية (IA)' : 'Scanner ordonnance / boîte (IA)'}
            </button>
            <button className="btn btn-primary" onClick={openNew}>
              <PlusCircle size={20} />
              {t(lang, 'addMedication')}
            </button>
          </div>
        )}
      </div>

      {medications.length === 0 ? (
        <div className="card" style={{ textAlign: 'center', padding: 36 }}>
          <p style={{ fontWeight: 700, fontSize: '1.1rem' }}>{t(lang, 'noMedsYet')}</p>
          {canEdit && (
            <button className="btn btn-primary" onClick={openNew}>
              <PlusCircle size={20} />
              {t(lang, 'addFirstMed')}
            </button>
          )}
        </div>
      ) : (
        <div className="grid-2">
          {medications.map((med) => (
            <div key={med.id} className="card" style={{ opacity: med.active ? 1 : 0.65 }}>
              <div style={{ display: 'flex', gap: 14, alignItems: 'flex-start' }}>
                <PillAvatar
                  photoUrl={med.photo_url}
                  colorTag={med.color_tag}
                  name={med.name}
                  size="sm"
                  onZoom={onZoomPhoto}
                />
                <div style={{ flex: 1 }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', gap: 8 }}>
                    <h3 style={{ margin: 0 }}>{med.name}</h3>
                    <span className={`badge ${med.active ? 'badge-success' : 'badge-neutral'}`}>
                      {med.active ? t(lang, 'active') : t(lang, 'inactive')}
                    </span>
                  </div>
                  <div style={{ fontWeight: 700, color: med.color_tag, marginTop: 4 }}>
                    {med.dosage_label || formatUnit(lang, med.quantity, med.unit)}
                  </div>
                  {med.instructions && (
                    <div style={{ fontSize: '0.9rem', color: 'var(--text-secondary)', marginTop: 4 }}>
                      {med.instructions}
                    </div>
                  )}
                </div>
              </div>

              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, marginTop: 14 }}>
                {med.schedule_times.map((tm) => (
                  <span
                    key={tm}
                    className="badge badge-accent"
                    style={{ fontSize: '0.98rem', fontVariantNumeric: 'tabular-nums' }}
                  >
                    <Clock size={14} /> {tm}
                  </span>
                ))}
              </div>

              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  marginTop: 14,
                  paddingTop: 12,
                  borderTop: '1px solid var(--border-subtle)',
                  fontSize: '0.85rem',
                  color: 'var(--text-muted)',
                  flexWrap: 'wrap',
                  gap: 8,
                }}
              >
                <span>
                  ⏱️ Alerte retard : +{med.grace_minutes} min
                  {med.stock_remaining !== null ? ` · Stock: ${med.stock_remaining}` : ''}
                </span>
                {canEdit && (
                  <div style={{ display: 'flex', gap: 8 }}>
                    <button className="btn btn-sm" onClick={() => openEdit(med)}>
                      <Edit3 size={15} />
                    </button>
                    <button className="btn btn-sm btn-ghost" onClick={() => handleDelete(med)}>
                      <Trash2 size={15} color="var(--danger)" />
                    </button>
                  </div>
                )}
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Add/Edit Medication Modal */}
      {modalOpen && (
        <div className="modal-backdrop" onClick={() => setModalOpen(false)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 16 }}>
              <h2 style={{ margin: 0 }}>
                {editingMed ? t(lang, 'editMedication') : t(lang, 'addMedication')}
              </h2>
              <button className="btn btn-sm btn-ghost" onClick={() => setModalOpen(false)}>
                <X size={20} />
              </button>
            </div>

            <form onSubmit={handleSave}>
              {/* Photo Upload */}
              <div className="field">
                <label>{t(lang, 'medPhoto')}</label>
                <div style={{ display: 'flex', alignItems: 'center', gap: 14, flexWrap: 'wrap' }}>
                  <PillAvatar
                    photoUrl={photoPreview}
                    colorTag={form.color_tag}
                    name={form.name || 'Med'}
                    size="sm"
                  />
                  <label className="btn btn-soft" style={{ cursor: 'pointer' }}>
                    <Camera size={18} />
                    {t(lang, 'takeOrPickPhoto')}
                    <input
                      type="file"
                      accept="image/*"
                      capture="environment"
                      style={{ display: 'none' }}
                      onChange={handlePhotoSelect}
                    />
                  </label>
                </div>
              </div>

              <div className="field">
                <label>{t(lang, 'medName')}</label>
                <input
                  className="input"
                  required
                  placeholder="Modopar 125, Sinemet, Stalevo…"
                  value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                />
              </div>

              <div className="grid-2">
                <div className="field">
                  <label>{t(lang, 'medQuantity')}</label>
                  <input
                    className="input"
                    type="number"
                    step="0.25"
                    min="0.25"
                    value={form.quantity}
                    onChange={(e) => setForm({ ...form, quantity: Number(e.target.value) || 1 })}
                  />
                </div>
                <div className="field">
                  <label>{t(lang, 'medUnit')}</label>
                  <select
                    value={form.unit}
                    onChange={(e) => setForm({ ...form, unit: e.target.value })}
                  >
                    <option value="comprimé">Comprimé / حبة</option>
                    <option value="gélule">Gélule / كبسولة</option>
                    <option value="gouttes">Gouttes / قطرات</option>
                    <option value="cuillère">Cuillère / ملعقة</option>
                    <option value="sachet">Sachet / كيس</option>
                    <option value="injection">Injection / حقنة</option>
                  </select>
                </div>
              </div>

              <div className="field">
                <label>{t(lang, 'medDosage')}</label>
                <input
                  className="input"
                  placeholder="Ex: 1 comprimé (100/25 mg) ou ½ comprimé"
                  value={form.dosage_label}
                  onChange={(e) => setForm({ ...form, dosage_label: e.target.value })}
                />
              </div>

              <div className="field">
                <label>{t(lang, 'medInstructions')}</label>
                <input
                  className="input"
                  placeholder="Ex: 30 min avant le repas avec un grand verre d’eau"
                  value={form.instructions}
                  onChange={(e) => setForm({ ...form, instructions: e.target.value })}
                />
              </div>

              {/* Parkinson Interval Helper */}
              <div
                style={{
                  background: 'var(--bg-surface)',
                  padding: 14,
                  borderRadius: 16,
                  marginBottom: 14,
                  border: '1px solid var(--border-subtle)',
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontWeight: 800, marginBottom: 10 }}>
                  <Sparkles size={18} color="var(--accent)" />
                  {t(lang, 'parkinsonHelper')}
                </div>
                <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'flex-end' }}>
                  <div style={{ flex: '1 1 95px' }}>
                    <label style={{ fontSize: '0.8rem', fontWeight: 700 }}>{t(lang, 'parkinsonStart')}</label>
                    <input
                      className="input"
                      type="time"
                      value={pkStart}
                      onChange={(e) => setPkStart(e.target.value)}
                    />
                  </div>
                  <div style={{ flex: '1 1 115px' }}>
                    <label style={{ fontSize: '0.8rem', fontWeight: 700 }}>{t(lang, 'parkinsonEvery')}</label>
                    <select
                      value={pkIntervalMin}
                      onChange={(e) => setPkIntervalMin(Number(e.target.value))}
                    >
                      <option value={180}>3h00</option>
                      <option value={210}>3h30</option>
                      <option value={240}>4h00</option>
                      <option value={300}>5h00</option>
                      <option value={360}>6h00</option>
                      <option value={480}>8h00</option>
                    </select>
                  </div>
                  <div style={{ flex: '0 1 80px' }}>
                    <label style={{ fontSize: '0.8rem', fontWeight: 700 }}>{t(lang, 'parkinsonCount')}</label>
                    <input
                      className="input"
                      type="number"
                      min={1}
                      max={10}
                      value={pkCount}
                      onChange={(e) => setPkCount(Number(e.target.value) || 4)}
                    />
                  </div>
                  <button
                    type="button"
                    className="btn btn-soft"
                    onClick={generateParkinsonTimes}
                  >
                    {t(lang, 'generateTimes')}
                  </button>
                </div>
              </div>

              {/* Exact Schedule Times */}
              <div className="field">
                <label>{t(lang, 'medTimes')}</label>
                <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginBottom: 8 }}>
                  {form.schedule_times.map((tm) => (
                    <span
                      key={tm}
                      className="badge badge-accent"
                      style={{ fontSize: '1rem', padding: '7px 12px' }}
                    >
                      {tm}
                      <button
                        type="button"
                        onClick={() => removeTimeChip(tm)}
                        style={{
                          background: 'none',
                          border: 'none',
                          cursor: 'pointer',
                          color: 'inherit',
                          padding: 0,
                          display: 'grid',
                        }}
                      >
                        <X size={15} />
                      </button>
                    </span>
                  ))}
                </div>
                <div style={{ display: 'flex', gap: 8 }}>
                  <input
                    className="input"
                    type="time"
                    value={newTime}
                    onChange={(e) => setNewTime(e.target.value)}
                    style={{ maxWidth: 160 }}
                  />
                  <button type="button" className="btn" onClick={addTimeChip}>
                    <Plus size={18} />
                    {t(lang, 'addTime')}
                  </button>
                </div>
              </div>

              <div className="grid-2">
                <div className="field">
                  <label>{t(lang, 'graceMinutes')}</label>
                  <select
                    value={form.grace_minutes}
                    onChange={(e) => setForm({ ...form, grace_minutes: Number(e.target.value) })}
                  >
                    <option value={5}>5 minutes</option>
                    <option value={10}>10 minutes</option>
                    <option value={15}>15 minutes (recommandé)</option>
                    <option value={20}>20 minutes</option>
                    <option value={30}>30 minutes</option>
                    <option value={45}>45 minutes</option>
                  </select>
                </div>
                <div className="field">
                  <label>{t(lang, 'stockRemaining')}</label>
                  <input
                    className="input"
                    type="number"
                    min={0}
                    placeholder="Ex: 30"
                    value={form.stock_remaining ?? ''}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        stock_remaining: e.target.value === '' ? null : Number(e.target.value),
                      })
                    }
                  />
                </div>
              </div>

              <div className="field">
                <label>{t(lang, 'colorTag')}</label>
                <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
                  {COLOR_PRESETS.map((c) => (
                    <button
                      key={c}
                      type="button"
                      onClick={() => setForm({ ...form, color_tag: c })}
                      style={{
                        width: 34,
                        height: 34,
                        borderRadius: '50%',
                        background: c,
                        border: form.color_tag === c ? '4px solid var(--text-primary)' : '2px solid transparent',
                        cursor: 'pointer',
                      }}
                    />
                  ))}
                </div>
              </div>

              <label style={{ display: 'flex', alignItems: 'center', gap: 10, fontWeight: 700, marginBottom: 18 }}>
                <input
                  type="checkbox"
                  checked={form.active}
                  onChange={(e) => setForm({ ...form, active: e.target.checked })}
                />
                {t(lang, 'active')}
              </label>

              <div style={{ display: 'flex', gap: 10, justifyContent: 'flex-end' }}>
                <button type="button" className="btn" onClick={() => setModalOpen(false)}>
                  {t(lang, 'cancel')}
                </button>
                <button type="submit" className="btn btn-primary" disabled={saving}>
                  {saving ? '…' : t(lang, 'save')}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {/* AI Prescription / Medication Box Scanner Modal */}
      {scanModalOpen && (
        <div className="modal-backdrop" onClick={() => setScanModalOpen(false)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 14 }}>
              <h2 style={{ margin: 0, display: 'flex', alignItems: 'center', gap: 8 }}>
                <Sparkles size={22} color="var(--accent)" />
                {lang === 'ar' ? 'مسح وصفة طبية بالذكاء الاصطناعي' : 'Scanner une ordonnance ou boîte (IA)'}
              </h2>
              <button className="btn btn-sm btn-ghost" onClick={() => setScanModalOpen(false)}>
                <X size={20} />
              </button>
            </div>

            <p style={{ color: 'var(--text-secondary)', marginTop: 0 }}>
              Prenez en photo une ordonnance ou une boîte de médicament : l’IA synchronisée depuis <code>oussamma.tn</code> extrait automatiquement le nom, le dosage, les consignes et les horaires.
            </p>

            <label className="btn btn-primary" style={{ width: '100%', cursor: 'pointer', marginBottom: 16 }}>
              <Camera size={20} />
              {scanning ? 'Analyse IA en cours…' : 'Prendre / choisir une photo d’ordonnance'}
              <input
                type="file"
                accept="image/*"
                capture="environment"
                disabled={scanning}
                style={{ display: 'none' }}
                onChange={handleScanFile}
              />
            </label>

            {scanNotes && (
              <div
                style={{
                  padding: 12,
                  borderRadius: 12,
                  background: 'var(--bg-surface)',
                  fontSize: '0.9rem',
                  marginBottom: 14,
                }}
              >
                ℹ️ {scanNotes}
              </div>
            )}

            {scannedMeds.length > 0 && (
              <div>
                <h3 style={{ marginTop: 0 }}>Médicaments détectés ({scannedMeds.length})</h3>
                {scannedMeds.map((m, idx) => (
                  <div
                    key={idx}
                    style={{
                      border: '1.5px solid var(--border-subtle)',
                      borderRadius: 14,
                      padding: 12,
                      marginBottom: 10,
                      background: 'var(--bg-canvas)',
                    }}
                  >
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8 }}>
                      <strong>{m.name}</strong>
                      <span className="badge badge-accent">{m.dosage_label}</span>
                    </div>
                    {m.instructions && (
                      <div style={{ fontSize: '0.88rem', color: 'var(--text-secondary)', marginTop: 4 }}>
                        {m.instructions}
                      </div>
                    )}
                    <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', marginTop: 8 }}>
                      {(m.schedule_times || []).map((tm: string) => (
                        <span key={tm} className="badge badge-neutral">
                          🕒 {tm}
                        </span>
                      ))}
                    </div>
                  </div>
                ))}

                <button
                  className="btn btn-success"
                  style={{ width: '100%', marginTop: 8 }}
                  disabled={saving}
                  onClick={() => handleImportScanned(scannedMeds)}
                >
                  ✅ Tout ajouter au traitement ({scannedMeds.length})
                </button>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
