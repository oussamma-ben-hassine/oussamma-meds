use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use chrono::Utc;
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use tokio::sync::{broadcast, RwLock};

use crate::models::{
    AiConfig, DesignConfig, MedsAppSettings, PatientSummary, RealtimeEvent,
    SyncedEcosystemConfig, User,
};

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub jwt_secret: String,
    pub public_base_url: String,
    pub oussamma_base_url: String,
    pub superadmin_email: String,
    pub allow_dev_sandbox: bool,
    pub photos_dir: PathBuf,
    pub apk_dir: PathBuf,
    pub http_client: reqwest::Client,
    pub cached_sync: Arc<RwLock<(SyncedEcosystemConfig, i64)>>,
    pub events_tx: broadcast::Sender<RealtimeEvent>,
}

impl AppState {
    pub fn emit_event(&self, event_type: &str, patient_id: i64, payload: serde_json::Value) {
        let _ = self.events_tx.send(RealtimeEvent {
            event_type: event_type.to_string(),
            patient_id,
            payload,
            timestamp: Utc::now().to_rfc3339(),
        });
    }
}

pub fn default_synced_config(superadmin_email: &str) -> SyncedEcosystemConfig {
    SyncedEcosystemConfig {
        connected: false,
        source: "Configuration locale par défaut".to_string(),
        synced_at: None,
        superadmin_email: superadmin_email.to_string(),
        design: DesignConfig::default(),
        ai_config: AiConfig::default(),
    }
}

pub fn init_db(db_path: &str, oussamma_base_url: &str) -> Result<Connection, String> {
    if let Some(parent) = std::path::Path::new(db_path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create db dir failed: {e}"))?;
    }
    let conn = Connection::open(db_path).map_err(|e| format!("open sqlite failed: {e}"))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|e| format!("pragma failed: {e}"))?;

    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sso_providers (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            slug TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            provider_type TEXT NOT NULL DEFAULT 'oidc',
            issuer_url TEXT NOT NULL DEFAULT '',
            authorize_url TEXT NOT NULL DEFAULT '',
            token_url TEXT NOT NULL DEFAULT '',
            userinfo_url TEXT NOT NULL DEFAULT '',
            client_id TEXT NOT NULL DEFAULT '',
            client_secret TEXT NOT NULL DEFAULT '',
            scopes TEXT NOT NULL DEFAULT 'openid profile email roles',
            is_primary INTEGER NOT NULL DEFAULT 0,
            is_active INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS oidc_states (
            state TEXT PRIMARY KEY,
            provider_slug TEXT NOT NULL,
            code_verifier TEXT NOT NULL,
            nonce TEXT NOT NULL,
            platform TEXT NOT NULL DEFAULT 'web',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            email TEXT NOT NULL UNIQUE,
            display_name TEXT NOT NULL DEFAULT '',
            avatar_url TEXT NOT NULL DEFAULT '',
            provider_slug TEXT NOT NULL DEFAULT 'oussamma',
            external_sub TEXT NOT NULL DEFAULT '',
            roles_json TEXT NOT NULL DEFAULT '[\"user\"]',
            phone TEXT NOT NULL DEFAULT '',
            language TEXT NOT NULL DEFAULT 'fr',
            timezone TEXT NOT NULL DEFAULT 'Africa/Tunis',
            senior_mode INTEGER NOT NULL DEFAULT 1,
            voice_enabled INTEGER NOT NULL DEFAULT 1,
            default_grace_minutes INTEGER NOT NULL DEFAULT 15,
            invite_code TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            last_login_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS medications (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            patient_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            dosage_label TEXT NOT NULL DEFAULT '',
            quantity REAL NOT NULL DEFAULT 1.0,
            unit TEXT NOT NULL DEFAULT 'comprimé',
            instructions TEXT NOT NULL DEFAULT '',
            color_tag TEXT NOT NULL DEFAULT '#2563eb',
            pill_shape TEXT NOT NULL DEFAULT 'round',
            photo_filename TEXT NOT NULL DEFAULT '',
            schedule_times_json TEXT NOT NULL DEFAULT '[]',
            days_of_week_json TEXT NOT NULL DEFAULT '[1,2,3,4,5,6,7]',
            grace_minutes INTEGER NOT NULL DEFAULT 15,
            active INTEGER NOT NULL DEFAULT 1,
            stock_remaining INTEGER,
            notes TEXT NOT NULL DEFAULT '',
            created_by INTEGER NOT NULL REFERENCES users(id),
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_medications_patient ON medications(patient_id, active);

        CREATE TABLE IF NOT EXISTS dose_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            medication_id INTEGER NOT NULL REFERENCES medications(id) ON DELETE CASCADE,
            patient_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            scheduled_date TEXT NOT NULL,
            scheduled_time TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'taken',
            taken_at TEXT,
            delay_minutes INTEGER,
            confirmed_by INTEGER REFERENCES users(id),
            note TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            UNIQUE(medication_id, scheduled_date, scheduled_time)
        );

        CREATE INDEX IF NOT EXISTS idx_dose_logs_patient_date ON dose_logs(patient_id, scheduled_date);

        CREATE TABLE IF NOT EXISTS care_links (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            patient_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            caregiver_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
            caregiver_email TEXT NOT NULL,
            relation_label TEXT NOT NULL DEFAULT 'Proche',
            can_edit INTEGER NOT NULL DEFAULT 1,
            alert_enabled INTEGER NOT NULL DEFAULT 1,
            status TEXT NOT NULL DEFAULT 'active',
            created_at TEXT NOT NULL,
            UNIQUE(patient_id, caregiver_email)
        );

        CREATE INDEX IF NOT EXISTS idx_care_links_caregiver ON care_links(caregiver_id, status);
        CREATE INDEX IF NOT EXISTS idx_care_links_email ON care_links(caregiver_email);

        CREATE TABLE IF NOT EXISTS alerts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            patient_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            medication_id INTEGER NOT NULL REFERENCES medications(id) ON DELETE CASCADE,
            scheduled_date TEXT NOT NULL,
            scheduled_time TEXT NOT NULL,
            delay_minutes INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'active',
            acknowledged_by INTEGER REFERENCES users(id),
            acknowledged_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            UNIQUE(medication_id, scheduled_date, scheduled_time)
        );

        CREATE INDEX IF NOT EXISTS idx_alerts_patient_status ON alerts(patient_id, status);

        CREATE TABLE IF NOT EXISTS push_subscriptions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            endpoint TEXT NOT NULL UNIQUE,
            p256dh TEXT NOT NULL,
            auth TEXT NOT NULL,
            user_agent TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_push_user ON push_subscriptions(user_id);

        CREATE TABLE IF NOT EXISTS quick_login_codes (
            code TEXT PRIMARY KEY,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_by INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            expires_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS care_share_tokens (
            token TEXT PRIMARY KEY,
            patient_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_by INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            can_edit INTEGER NOT NULL DEFAULT 1,
            alert_enabled INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_care_share_patient ON care_share_tokens(patient_id);

        CREATE TABLE IF NOT EXISTS symptom_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            patient_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            state TEXT NOT NULL,
            note TEXT NOT NULL DEFAULT '',
            created_by INTEGER NOT NULL REFERENCES users(id),
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_symptom_patient ON symptom_logs(patient_id, created_at);
        ",
    )
    .map_err(|e| format!("schema init failed: {e}"))?;

    // Seed primary SSO provider: oussamma.tn
    let base = oussamma_base_url.trim_end_matches('/');
    let env_cid = std::env::var("OUSSAMMA_SSO_CLIENT_ID").unwrap_or_default();
    let env_csec = std::env::var("OUSSAMMA_SSO_CLIENT_SECRET").unwrap_or_default();
    let now = Utc::now().to_rfc3339();

    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sso_providers WHERE slug = 'oussamma'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    if exists == 0 {
        conn.execute(
            "INSERT INTO sso_providers
             (slug, name, provider_type, issuer_url, authorize_url, token_url, userinfo_url,
              client_id, client_secret, scopes, is_primary, is_active, created_at)
             VALUES ('oussamma', 'oussamma.tn', 'oussamma', ?1, ?2, ?3, ?4, ?5, ?6,
                     'openid profile email roles', 1, 1, ?7)",
            params![
                base,
                format!("{base}/oauth/authorize"),
                format!("{base}/oauth/token"),
                format!("{base}/oauth/userinfo"),
                env_cid,
                env_csec,
                now
            ],
        )
        .map_err(|e| format!("seed sso failed: {e}"))?;
    } else if !env_cid.is_empty() && !env_csec.is_empty() {
        let _ = conn.execute(
            "UPDATE sso_providers
             SET client_id = CASE WHEN client_id = '' THEN ?1 ELSE client_id END,
                 client_secret = CASE WHEN client_secret = '' THEN ?2 ELSE client_secret END
             WHERE slug = 'oussamma'",
            params![env_cid, env_csec],
        );
    }

    // Seed sync client credentials from env if present and not yet saved
    let env_sync_cid = std::env::var("OUSSAMMA_SYNC_CLIENT_ID").unwrap_or_default();
    let env_sync_csec = std::env::var("OUSSAMMA_SYNC_CLIENT_SECRET").unwrap_or_default();
    if !env_sync_cid.is_empty() && !env_sync_csec.is_empty() {
        let mut settings = load_meds_settings(&conn);
        if settings.sync_client_id.is_empty() {
            let jwt_secret = std::env::var("JWT_SECRET").unwrap_or_default();
            settings.sync_client_id = env_sync_cid;
            settings.sync_client_secret_enc = crate::crypto::encrypt(&jwt_secret, &env_sync_csec);
            let _ = save_meds_settings(&conn, &settings);
        }
    }

    Ok(conn)
}

pub fn generate_invite_code() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut buf = [0u8; 6];
    OsRng.fill_bytes(&mut buf);
    let mut code = String::from("MED-");
    for b in buf {
        code.push(CHARS[(b as usize) % CHARS.len()] as char);
    }
    code
}

pub fn get_setting<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match raw {
        Some(s) => serde_json::from_str(&s)
            .map(Some)
            .map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

pub fn set_setting<T: Serialize>(conn: &Connection, key: &str, value: &T) -> Result<(), String> {
    let raw = serde_json::to_string(value).map_err(|e| e.to_string())?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![key, raw, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_meds_settings(conn: &Connection) -> MedsAppSettings {
    get_setting::<MedsAppSettings>(conn, "meds_settings")
        .ok()
        .flatten()
        .unwrap_or_else(|| MedsAppSettings {
            sync_client_id: String::new(),
            sync_client_secret_enc: String::new(),
            global_default_grace_minutes: 15,
            default_timezone: "Africa/Tunis".to_string(),
        })
}

pub fn save_meds_settings(conn: &Connection, settings: &MedsAppSettings) -> Result<(), String> {
    set_setting(conn, "meds_settings", settings)
}

fn map_user_row(r: &rusqlite::Row) -> rusqlite::Result<User> {
    let roles_json: String = r.get(6)?;
    let roles: Vec<String> = serde_json::from_str(&roles_json).unwrap_or_else(|_| vec!["user".into()]);
    Ok(User {
        id: r.get(0)?,
        email: r.get(1)?,
        display_name: r.get(2)?,
        avatar_url: r.get(3)?,
        provider_slug: r.get(4)?,
        external_sub: r.get(5)?,
        roles,
        phone: r.get(7)?,
        language: r.get(8)?,
        timezone: r.get(9)?,
        senior_mode: r.get::<_, i64>(10)? != 0,
        voice_enabled: r.get::<_, i64>(11)? != 0,
        default_grace_minutes: r.get(12)?,
        invite_code: r.get(13)?,
        created_at: r.get(14)?,
        last_login_at: r.get(15)?,
    })
}

const USER_SELECT: &str = "SELECT id, email, display_name, avatar_url, provider_slug, external_sub,
    roles_json, phone, language, timezone, senior_mode, voice_enabled, default_grace_minutes,
    invite_code, created_at, last_login_at FROM users";

pub fn load_user_by_id(conn: &Connection, id: i64) -> Result<Option<User>, String> {
    conn.query_row(&format!("{USER_SELECT} WHERE id = ?1"), params![id], map_user_row)
        .optional()
        .map_err(|e| e.to_string())
}

pub fn load_user_by_email(conn: &Connection, email: &str) -> Result<Option<User>, String> {
    conn.query_row(
        &format!("{USER_SELECT} WHERE lower(email) = lower(?1)"),
        params![email.trim()],
        map_user_row,
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn load_user_by_invite_code(conn: &Connection, code: &str) -> Result<Option<User>, String> {
    conn.query_row(
        &format!("{USER_SELECT} WHERE upper(invite_code) = upper(?1)"),
        params![code.trim()],
        map_user_row,
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn load_all_users(conn: &Connection) -> Result<Vec<User>, String> {
    let mut stmt = conn
        .prepare(&format!("{USER_SELECT} ORDER BY id ASC"))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], map_user_row)
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

pub fn user_to_summary(u: &User) -> PatientSummary {
    PatientSummary {
        id: u.id,
        email: u.email.clone(),
        display_name: if u.display_name.trim().is_empty() {
            u.email.clone()
        } else {
            u.display_name.clone()
        },
        phone: u.phone.clone(),
        language: u.language.clone(),
        timezone: u.timezone.clone(),
        senior_mode: u.senior_mode,
        voice_enabled: u.voice_enabled,
    }
}

pub fn upsert_sso_user(
    conn: &Connection,
    email: &str,
    display_name: &str,
    avatar_url: &str,
    provider_slug: &str,
    external_sub: &str,
    mut roles: Vec<String>,
    superadmin_email: &str,
) -> Result<User, String> {
    let email_norm = email.trim().to_lowercase();
    if !superadmin_email.is_empty() && email_norm == superadmin_email.trim().to_lowercase() {
        if !roles.iter().any(|r| r == "super-admin") {
            roles.push("super-admin".to_string());
        }
    }
    if roles.is_empty() {
        roles.push("user".to_string());
    }
    let roles_json = serde_json::to_string(&roles).unwrap_or_else(|_| "[\"user\"]".into());
    let now = Utc::now().to_rfc3339();
    let clean_name = if display_name.trim().is_empty() {
        email_norm.split('@').next().unwrap_or("Utilisateur").to_string()
    } else {
        display_name.trim().to_string()
    };

    if let Some(existing) = load_user_by_email(conn, &email_norm)? {
        conn.execute(
            "UPDATE users SET
                display_name = CASE WHEN display_name = '' THEN ?1 ELSE display_name END,
                avatar_url = CASE WHEN ?2 != '' THEN ?2 ELSE avatar_url END,
                provider_slug = ?3,
                external_sub = CASE WHEN ?4 != '' THEN ?4 ELSE external_sub END,
                roles_json = ?5,
                last_login_at = ?6
             WHERE id = ?7",
            params![clean_name, avatar_url, provider_slug, external_sub, roles_json, now, existing.id],
        )
        .map_err(|e| e.to_string())?;
        // Auto-activate any pending caregiver invitations matching this email
        let _ = conn.execute(
            "UPDATE care_links SET caregiver_id = ?1, status = 'active'
             WHERE lower(caregiver_email) = lower(?2) AND (caregiver_id IS NULL OR status = 'pending')",
            params![existing.id, email_norm],
        );
        load_user_by_id(conn, existing.id)?.ok_or_else(|| "User vanished".to_string())
    } else {
        let mut invite_code = generate_invite_code();
        for _ in 0..8 {
            let clash: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE invite_code = ?1",
                    params![invite_code],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if clash == 0 {
                break;
            }
            invite_code = generate_invite_code();
        }
        let defaults = load_meds_settings(conn);
        conn.execute(
            "INSERT INTO users (email, display_name, avatar_url, provider_slug, external_sub,
                roles_json, timezone, default_grace_minutes, invite_code, created_at, last_login_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
            params![
                email_norm,
                clean_name,
                avatar_url,
                provider_slug,
                external_sub,
                roles_json,
                defaults.default_timezone,
                defaults.global_default_grace_minutes,
                invite_code,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
        let new_id = conn.last_insert_rowid();
        // Activate any pending caregiver invites for this email
        let _ = conn.execute(
            "UPDATE care_links SET caregiver_id = ?1, status = 'active'
             WHERE lower(caregiver_email) = lower(?2) AND (caregiver_id IS NULL OR status = 'pending')",
            params![new_id, email_norm],
        );
        load_user_by_id(conn, new_id)?.ok_or_else(|| "User insert readback failed".to_string())
    }
}

/// Returns (can_view, can_edit) for `actor` accessing `patient_id`.
pub fn patient_access(conn: &Connection, actor: &User, patient_id: i64) -> (bool, bool) {
    if actor.is_superadmin() || actor.id == patient_id {
        return (true, true);
    }
    let link: Option<i64> = conn
        .query_row(
            "SELECT can_edit FROM care_links
             WHERE patient_id = ?1 AND (caregiver_id = ?2 OR lower(caregiver_email) = lower(?3))
               AND status = 'active'",
            params![patient_id, actor.id, actor.email],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    match link {
        Some(can_edit) => (true, can_edit != 0),
        None => (false, false),
    }
}
