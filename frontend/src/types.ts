export type Lang = 'fr' | 'ar';

export interface DesignConfig {
  theme: string;
  custom_accent: string;
}

export interface PublicSsoProvider {
  slug: string;
  name: string;
  provider_type: string;
  is_primary: boolean;
  configured: boolean;
}

export interface BootstrapResponse {
  service: string;
  version: string;
  public_base_url: string;
  oussamma_base_url: string;
  allow_dev_sandbox: boolean;
  design: DesignConfig;
  ai_ready: boolean;
  ai_provider: string;
  ai_model: string;
  sso_providers: PublicSsoProvider[];
  apk_available: boolean;
  apk_size_bytes: number;
}

export interface User {
  id: number;
  email: string;
  display_name: string;
  avatar_url: string;
  provider_slug: string;
  external_sub: string;
  roles: string[];
  phone: string;
  language: Lang;
  timezone: string;
  senior_mode: boolean;
  voice_enabled: boolean;
  default_grace_minutes: number;
  invite_code: string;
  created_at: string;
  last_login_at: string;
}

export interface PatientSummary {
  id: number;
  email: string;
  display_name: string;
  phone: string;
  language: Lang;
  timezone: string;
  senior_mode: boolean;
  voice_enabled: boolean;
}

export interface Medication {
  id: number;
  patient_id: number;
  name: string;
  dosage_label: string;
  quantity: number;
  unit: string;
  instructions: string;
  color_tag: string;
  pill_shape: string;
  photo_url: string;
  schedule_times: string[];
  days_of_week: number[];
  grace_minutes: number;
  active: boolean;
  stock_remaining: number | null;
  notes: string;
  created_by: number;
  created_at: string;
  updated_at: string;
}

export interface MedicationInput {
  name: string;
  dosage_label: string;
  quantity: number;
  unit: string;
  instructions: string;
  color_tag: string;
  pill_shape: string;
  schedule_times: string[];
  days_of_week: number[];
  grace_minutes: number;
  active: boolean;
  stock_remaining: number | null;
  notes: string;
}

export interface DoseSlot {
  slot_key: string;
  medication_id: number;
  patient_id: number;
  medication_name: string;
  dosage_label: string;
  quantity: number;
  unit: string;
  instructions: string;
  color_tag: string;
  pill_shape: string;
  photo_url: string;
  scheduled_date: string;
  scheduled_time: string;
  period: 'morning' | 'midday' | 'afternoon' | 'evening';
  grace_minutes: number;
  status: 'upcoming' | 'due_now' | 'overdue' | 'taken' | 'skipped';
  minutes_delta: number;
  log_id: number | null;
  taken_at: string | null;
  delay_minutes: number | null;
  confirmed_by: number | null;
  confirmed_by_name: string | null;
  note: string;
}

export interface DailyScheduleResponse {
  patient: PatientSummary;
  date: string;
  local_time: string;
  timezone: string;
  can_edit: boolean;
  slots: DoseSlot[];
  total_count: number;
  taken_count: number;
  overdue_count: number;
  due_now_count: number;
  skipped_count: number;
  adherence_pct: number;
  next_slot: DoseSlot | null;
  urgent_slot: DoseSlot | null;
}

export interface LateAlertView {
  id: number;
  patient_id: number;
  patient_name: string;
  patient_phone: string;
  medication_id: number;
  medication_name: string;
  dosage_label: string;
  photo_url: string;
  scheduled_date: string;
  scheduled_time: string;
  delay_minutes: number;
  status: 'active' | 'acknowledged' | 'resolved';
  acknowledged_by_name: string | null;
  acknowledged_at: string | null;
  created_at: string;
}

export interface CareLinkView {
  id: number;
  patient_id: number;
  patient_name: string;
  patient_email: string;
  patient_phone: string;
  caregiver_id: number | null;
  caregiver_email: string;
  caregiver_name: string;
  caregiver_phone: string;
  relation_label: string;
  can_edit: boolean;
  alert_enabled: boolean;
  status: 'active' | 'pending';
  created_at: string;
}

export interface FollowedPatientCard {
  link_id: number;
  patient: PatientSummary;
  relation_label: string;
  can_edit: boolean;
  alert_enabled: boolean;
  today_total: number;
  today_taken: number;
  today_overdue: number;
  adherence_pct: number;
  next_dose_time: string | null;
  next_dose_name: string | null;
  active_alerts: LateAlertView[];
}

export interface CareOverviewResponse {
  my_invite_code: string;
  following: FollowedPatientCard[];
  caregivers: CareLinkView[];
}

export interface UpcomingAlarmItem {
  notification_id: number;
  medication_id: number;
  medication_name: string;
  dosage_label: string;
  quantity: number;
  unit: string;
  instructions: string;
  photo_url: string;
  scheduled_date: string;
  scheduled_time: string;
  fire_at_iso: string;
  fire_at_ms: number;
  grace_minutes: number;
}

export interface HistoryLogItem {
  id: number;
  medication_id: number;
  medication_name: string;
  dosage_label: string;
  color_tag: string;
  scheduled_date: string;
  scheduled_time: string;
  status: 'taken' | 'skipped';
  taken_at: string | null;
  delay_minutes: number | null;
  confirmed_by_name: string | null;
  note: string;
}

export interface SymptomLogItem {
  id: number;
  state: 'good' | 'off' | 'tremor';
  note: string;
  created_by_name: string | null;
  created_at: string;
}

export interface HistoryResponse {
  patient: PatientSummary;
  days: number;
  taken_count: number;
  on_time_count: number;
  on_time_pct: number;
  avg_delay_minutes: number;
  logs: HistoryLogItem[];
  symptoms?: SymptomLogItem[];
}
