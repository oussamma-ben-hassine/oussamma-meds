use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignConfig {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub custom_accent: String,
}

fn default_theme() -> String {
    "mediterranean-day".to_string()
}

impl Default for DesignConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            custom_accent: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AiConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub endpoint_url: String,
    #[serde(default)]
    pub system_prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedEcosystemConfig {
    pub connected: bool,
    pub source: String,
    pub synced_at: Option<String>,
    pub superadmin_email: String,
    pub design: DesignConfig,
    pub ai_config: AiConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicSsoProvider {
    pub slug: String,
    pub name: String,
    pub provider_type: String,
    pub is_primary: bool,
    pub configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SsoProvider {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub provider_type: String,
    pub issuer_url: String,
    pub authorize_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub scopes: String,
    pub is_primary: bool,
    pub is_active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SsoProviderInput {
    pub slug: String,
    pub name: String,
    #[serde(default = "default_oidc_type")]
    pub provider_type: String,
    #[serde(default)]
    pub issuer_url: String,
    #[serde(default)]
    pub authorize_url: String,
    #[serde(default)]
    pub token_url: String,
    #[serde(default)]
    pub userinfo_url: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_scopes")]
    pub scopes: String,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default = "default_true")]
    pub is_active: bool,
}

fn default_oidc_type() -> String {
    "oidc".to_string()
}
fn default_scopes() -> String {
    "openid profile email roles".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MedsAppSettings {
    #[serde(default)]
    pub sync_client_id: String,
    #[serde(default)]
    pub sync_client_secret_enc: String,
    #[serde(default = "default_grace")]
    pub global_default_grace_minutes: i64,
    #[serde(default = "default_tz")]
    pub default_timezone: String,
}

fn default_grace() -> i64 {
    15
}
fn default_tz() -> String {
    "Africa/Tunis".to_string()
}

/// Unified account: every user can manage their own medication schedule (patient)
/// AND follow one or multiple patients (caregiver). Super-admin sees everything.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub display_name: String,
    pub avatar_url: String,
    pub provider_slug: String,
    pub external_sub: String,
    pub roles: Vec<String>,
    pub phone: String,
    pub language: String,      // "fr" | "ar"
    pub timezone: String,      // e.g. "Africa/Tunis", "Europe/Paris"
    pub senior_mode: bool,     // High-contrast / giant controls UI
    pub voice_enabled: bool,   // Read medication reminders aloud
    pub default_grace_minutes: i64,
    pub invite_code: String,   // e.g. "MED-7K4P" so caregivers can link easily
    pub created_at: String,
    pub last_login_at: String,
}

impl User {
    pub fn is_superadmin(&self) -> bool {
        self.roles
            .iter()
            .any(|r| r == "super-admin" || r == "admin")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateProfileInput {
    pub display_name: Option<String>,
    pub phone: Option<String>,
    pub language: Option<String>,
    pub timezone: Option<String>,
    pub senior_mode: Option<bool>,
    pub voice_enabled: Option<bool>,
    pub default_grace_minutes: Option<i64>,
    pub regenerate_invite_code: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Medication {
    pub id: i64,
    pub patient_id: i64,
    pub name: String,
    pub dosage_label: String,
    pub quantity: f64,
    pub unit: String,
    pub instructions: String,
    pub color_tag: String,
    pub pill_shape: String,
    pub photo_url: String,
    pub schedule_times: Vec<String>, // ["07:30", "11:30", "15:30", "19:30"]
    pub days_of_week: Vec<i32>,      // 1=Mon .. 7=Sun
    pub grace_minutes: i64,
    pub active: bool,
    pub stock_remaining: Option<i64>,
    pub notes: String,
    pub created_by: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MedicationInput {
    pub name: String,
    #[serde(default)]
    pub dosage_label: String,
    #[serde(default = "default_quantity")]
    pub quantity: f64,
    #[serde(default = "default_unit")]
    pub unit: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default = "default_color")]
    pub color_tag: String,
    #[serde(default = "default_shape")]
    pub pill_shape: String,
    pub schedule_times: Vec<String>,
    #[serde(default = "default_days")]
    pub days_of_week: Vec<i32>,
    #[serde(default = "default_grace")]
    pub grace_minutes: i64,
    #[serde(default = "default_true")]
    pub active: bool,
    pub stock_remaining: Option<i64>,
    #[serde(default)]
    pub notes: String,
}

fn default_quantity() -> f64 {
    1.0
}
fn default_unit() -> String {
    "comprimé".to_string()
}
fn default_color() -> String {
    "#2563eb".to_string()
}
fn default_shape() -> String {
    "round".to_string()
}
fn default_days() -> Vec<i32> {
    vec![1, 2, 3, 4, 5, 6, 7]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoseSlot {
    pub slot_key: String, // "{med_id}:{date}:{time}"
    pub medication_id: i64,
    pub patient_id: i64,
    pub medication_name: String,
    pub dosage_label: String,
    pub quantity: f64,
    pub unit: String,
    pub instructions: String,
    pub color_tag: String,
    pub pill_shape: String,
    pub photo_url: String,
    pub scheduled_date: String, // YYYY-MM-DD in patient's TZ
    pub scheduled_time: String, // HH:MM
    pub period: String,         // morning | midday | afternoon | evening
    pub grace_minutes: i64,
    pub status: String,         // upcoming | due_now | overdue | taken | skipped
    pub minutes_delta: i64,     // positive = minutes late, negative = minutes until
    pub log_id: Option<i64>,
    pub taken_at: Option<String>,
    pub delay_minutes: Option<i64>,
    pub confirmed_by: Option<i64>,
    pub confirmed_by_name: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyScheduleResponse {
    pub patient: PatientSummary,
    pub date: String,
    pub local_time: String,
    pub timezone: String,
    pub can_edit: bool,
    pub slots: Vec<DoseSlot>,
    pub total_count: usize,
    pub taken_count: usize,
    pub overdue_count: usize,
    pub due_now_count: usize,
    pub skipped_count: usize,
    pub adherence_pct: i64,
    pub next_slot: Option<DoseSlot>,
    pub urgent_slot: Option<DoseSlot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatientSummary {
    pub id: i64,
    pub email: String,
    pub display_name: String,
    pub phone: String,
    pub language: String,
    pub timezone: String,
    pub senior_mode: bool,
    pub voice_enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfirmDoseInput {
    pub patient_id: Option<i64>,
    pub medication_id: i64,
    pub scheduled_date: String,
    pub scheduled_time: String,
    #[serde(default = "default_taken")]
    pub status: String, // "taken" | "skipped"
    #[serde(default)]
    pub note: String,
}

fn default_taken() -> String {
    "taken".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct UndoDoseInput {
    pub medication_id: i64,
    pub scheduled_date: String,
    pub scheduled_time: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CareLinkView {
    pub id: i64,
    pub patient_id: i64,
    pub patient_name: String,
    pub patient_email: String,
    pub patient_phone: String,
    pub caregiver_id: Option<i64>,
    pub caregiver_email: String,
    pub caregiver_name: String,
    pub caregiver_phone: String,
    pub relation_label: String,
    pub can_edit: bool,
    pub alert_enabled: bool,
    pub status: String, // active | pending
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowedPatientCard {
    pub link_id: i64,
    pub patient: PatientSummary,
    pub relation_label: String,
    pub can_edit: bool,
    pub alert_enabled: bool,
    pub today_total: usize,
    pub today_taken: usize,
    pub today_overdue: usize,
    pub adherence_pct: i64,
    pub next_dose_time: Option<String>,
    pub next_dose_name: Option<String>,
    pub active_alerts: Vec<LateAlertView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LateAlertView {
    pub id: i64,
    pub patient_id: i64,
    pub patient_name: String,
    pub patient_phone: String,
    pub medication_id: i64,
    pub medication_name: String,
    pub dosage_label: String,
    pub photo_url: String,
    pub scheduled_date: String,
    pub scheduled_time: String,
    pub delay_minutes: i64,
    pub status: String, // active | acknowledged | resolved
    pub acknowledged_by_name: Option<String>,
    pub acknowledged_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpcomingAlarmItem {
    pub notification_id: i32,
    pub medication_id: i64,
    pub medication_name: String,
    pub dosage_label: String,
    pub quantity: f64,
    pub unit: String,
    pub instructions: String,
    pub photo_url: String,
    pub scheduled_date: String,
    pub scheduled_time: String,
    pub fire_at_iso: String,
    pub fire_at_ms: i64,
    pub grace_minutes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeEvent {
    pub event_type: String, // "dose_updated" | "late_alert" | "alert_updated" | "medication_updated"
    pub patient_id: i64,
    pub payload: serde_json::Value,
    pub timestamp: String,
}
