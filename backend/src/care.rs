use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::json;

use crate::{
    auth::{api_error, db_err, ApiResult, AuthUser},
    db::{load_user_by_email, load_user_by_id, load_user_by_invite_code, AppState},
    meds::build_daily_schedule,
    models::{CareLinkView, FollowedPatientCard, LateAlertView},
};

pub fn load_active_alerts_for_patient(
    conn: &Connection,
    patient_id: i64,
    only_unresolved: bool,
) -> Vec<LateAlertView> {
    let filter = if only_unresolved {
        "AND a.status != 'resolved'"
    } else {
        ""
    };
    let sql = format!(
        "SELECT a.id, a.patient_id, p.display_name, p.phone, a.medication_id, m.name,
                m.dosage_label, m.photo_filename, a.scheduled_date, a.scheduled_time,
                a.delay_minutes, a.status, u.display_name, a.acknowledged_at, a.created_at
         FROM alerts a
         JOIN users p ON p.id = a.patient_id
         JOIN medications m ON m.id = a.medication_id
         LEFT JOIN users u ON u.id = a.acknowledged_by
         WHERE a.patient_id = ?1 {filter}
         ORDER BY a.created_at DESC
         LIMIT 50"
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    stmt.query_map(params![patient_id], |r| {
        let photo_fn: String = r.get(7)?;
        Ok(LateAlertView {
            id: r.get(0)?,
            patient_id: r.get(1)?,
            patient_name: r.get(2)?,
            patient_phone: r.get(3)?,
            medication_id: r.get(4)?,
            medication_name: r.get(5)?,
            dosage_label: r.get(6)?,
            photo_url: if photo_fn.is_empty() {
                String::new()
            } else {
                format!("/api/photos/{photo_fn}")
            },
            scheduled_date: r.get(8)?,
            scheduled_time: r.get(9)?,
            delay_minutes: r.get(10)?,
            status: r.get(11)?,
            acknowledged_by_name: r.get(12)?,
            acknowledged_at: r.get(13)?,
            created_at: r.get(14)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub async fn get_care_overview_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> ApiResult<serde_json::Value> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    // 1. Patients that THIS user follows
    let mut stmt = conn
        .prepare(
            "SELECT id, patient_id, relation_label, can_edit, alert_enabled
             FROM care_links
             WHERE (caregiver_id = ?1 OR lower(caregiver_email) = lower(?2))
               AND status = 'active'
             ORDER BY id ASC",
        )
        .map_err(db_err)?;

    let link_rows: Vec<(i64, i64, String, bool, bool)> = stmt
        .query_map(params![auth.user.id, auth.user.email], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, i64>(3)? != 0,
                r.get::<_, i64>(4)? != 0,
            ))
        })
        .map_err(db_err)?
        .flatten()
        .collect();

    let mut following: Vec<FollowedPatientCard> = Vec::new();
    for (link_id, patient_id, relation_label, can_edit, alert_enabled) in link_rows {
        let Ok(Some(patient)) = load_user_by_id(&conn, patient_id) else {
            continue;
        };
        let sched = match build_daily_schedule(&conn, &patient, None, can_edit) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let active_alerts = load_active_alerts_for_patient(&conn, patient_id, true);
        following.push(FollowedPatientCard {
            link_id,
            patient: sched.patient,
            relation_label,
            can_edit,
            alert_enabled,
            today_total: sched.total_count,
            today_taken: sched.taken_count,
            today_overdue: sched.overdue_count,
            adherence_pct: sched.adherence_pct,
            next_dose_time: sched.next_slot.as_ref().map(|s| s.scheduled_time.clone()),
            next_dose_name: sched.next_slot.as_ref().map(|s| s.medication_name.clone()),
            active_alerts,
        });
    }

    // 2. Caregivers following THIS user (as a patient)
    let mut cg_stmt = conn
        .prepare(
            "SELECT cl.id, cl.patient_id, p.display_name, p.email, p.phone,
                    cl.caregiver_id, cl.caregiver_email, COALESCE(c.display_name, cl.caregiver_email),
                    COALESCE(c.phone, ''), cl.relation_label, cl.can_edit, cl.alert_enabled,
                    cl.status, cl.created_at
             FROM care_links cl
             JOIN users p ON p.id = cl.patient_id
             LEFT JOIN users c ON c.id = cl.caregiver_id
             WHERE cl.patient_id = ?1
             ORDER BY cl.id ASC",
        )
        .map_err(db_err)?;

    let caregivers: Vec<CareLinkView> = cg_stmt
        .query_map(params![auth.user.id], |r| {
            Ok(CareLinkView {
                id: r.get(0)?,
                patient_id: r.get(1)?,
                patient_name: r.get(2)?,
                patient_email: r.get(3)?,
                patient_phone: r.get(4)?,
                caregiver_id: r.get(5)?,
                caregiver_email: r.get(6)?,
                caregiver_name: r.get(7)?,
                caregiver_phone: r.get(8)?,
                relation_label: r.get(9)?,
                can_edit: r.get::<_, i64>(10)? != 0,
                alert_enabled: r.get::<_, i64>(11)? != 0,
                status: r.get(12)?,
                created_at: r.get(13)?,
            })
        })
        .map_err(db_err)?
        .flatten()
        .collect();

    Ok(Json(json!({
        "my_invite_code": auth.user.invite_code,
        "following": following,
        "caregivers": caregivers,
    })))
}

#[derive(Debug, Deserialize)]
pub struct FollowByCodeInput {
    pub invite_code: String,
    #[serde(default = "default_relation")]
    pub relation_label: String,
}

fn default_relation() -> String {
    "Famille".to_string()
}

pub async fn follow_by_code_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<FollowByCodeInput>,
) -> ApiResult<serde_json::Value> {
    let code = input.invite_code.trim().to_uppercase();
    if code.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Code d'invitation requis."));
    }
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let patient = load_user_by_invite_code(&conn, &code)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Aucun compte trouvé avec ce code d'invitation."))?;

    if patient.id == auth.user.id {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Vous ne pouvez pas vous suivre vous-même (vous avez déjà accès à votre espace).",
        ));
    }

    let now = Utc::now().to_rfc3339();
    let rel = if input.relation_label.trim().is_empty() {
        "Famille".to_string()
    } else {
        input.relation_label.trim().to_string()
    };

    conn.execute(
        "INSERT INTO care_links
         (patient_id, caregiver_id, caregiver_email, relation_label, can_edit, alert_enabled, status, created_at)
         VALUES (?1, ?2, ?3, ?4, 1, 1, 'active', ?5)
         ON CONFLICT(patient_id, caregiver_email) DO UPDATE SET
            caregiver_id = excluded.caregiver_id,
            relation_label = excluded.relation_label,
            status = 'active'",
        params![patient.id, auth.user.id, auth.user.email, rel, now],
    )
    .map_err(db_err)?;

    Ok(Json(json!({
        "ok": true,
        "patient_id": patient.id,
        "patient_name": patient.display_name,
    })))
}

#[derive(Debug, Deserialize)]
pub struct InviteCaregiverInput {
    pub patient_id: Option<i64>,
    pub caregiver_email: String,
    #[serde(default = "default_relation")]
    pub relation_label: String,
    #[serde(default = "default_true_val")]
    pub can_edit: bool,
    #[serde(default = "default_true_val")]
    pub alert_enabled: bool,
}
fn default_true_val() -> bool {
    true
}

pub async fn invite_caregiver_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<InviteCaregiverInput>,
) -> ApiResult<serde_json::Value> {
    let email = input.caregiver_email.trim().to_lowercase();
    if email.is_empty() || !email.contains('@') {
        return Err(api_error(StatusCode::BAD_REQUEST, "Adresse e-mail de l'aidant invalide."));
    }
    let target_patient_id = match input.patient_id {
        Some(pid) if pid != auth.user.id => {
            if !auth.is_superadmin() {
                return Err(api_error(StatusCode::FORBIDDEN, "Permission refusée."));
            }
            pid
        }
        _ => auth.user.id,
    };

    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let existing_cg = load_user_by_email(&conn, &email).map_err(db_err)?;
    let (cg_id, status) = match existing_cg {
        Some(u) => {
            if u.id == target_patient_id {
                return Err(api_error(StatusCode::BAD_REQUEST, "Le patient est déjà propriétaire de son suivi."));
            }
            (Some(u.id), "active")
        }
        None => (None, "pending"),
    };

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO care_links
         (patient_id, caregiver_id, caregiver_email, relation_label, can_edit, alert_enabled, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(patient_id, caregiver_email) DO UPDATE SET
            caregiver_id = COALESCE(excluded.caregiver_id, care_links.caregiver_id),
            relation_label = excluded.relation_label,
            can_edit = excluded.can_edit,
            alert_enabled = excluded.alert_enabled,
            status = excluded.status",
        params![
            target_patient_id,
            cg_id,
            email,
            input.relation_label.trim(),
            if input.can_edit { 1 } else { 0 },
            if input.alert_enabled { 1 } else { 0 },
            status,
            now
        ],
    )
    .map_err(db_err)?;

    Ok(Json(json!({ "ok": true, "status": status })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateCareLinkInput {
    pub relation_label: Option<String>,
    pub can_edit: Option<bool>,
    pub alert_enabled: Option<bool>,
}

pub async fn update_care_link_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(link_id): Path<i64>,
    Json(input): Json<UpdateCareLinkInput>,
) -> ApiResult<serde_json::Value> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let row: Option<(i64, Option<i64>, String, i64, i64)> = conn
        .query_row(
            "SELECT patient_id, caregiver_id, relation_label, can_edit, alert_enabled FROM care_links WHERE id = ?1",
            params![link_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .ok();
    let Some((patient_id, caregiver_id, mut rel, mut can_edit, mut alert_enabled)) = row else {
        return Err(api_error(StatusCode::NOT_FOUND, "Lien de suivi introuvable."));
    };
    let is_patient = auth.user.id == patient_id;
    let is_caregiver = caregiver_id == Some(auth.user.id);
    if !auth.is_superadmin() && !is_patient && !is_caregiver {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès refusé."));
    }
    if let Some(r) = input.relation_label {
        rel = r.trim().to_string();
    }
    if (is_patient || auth.is_superadmin()) && input.can_edit.is_some() {
        can_edit = if input.can_edit.unwrap() { 1 } else { 0 };
    }
    if let Some(ae) = input.alert_enabled {
        alert_enabled = if ae { 1 } else { 0 };
    }
    conn.execute(
        "UPDATE care_links SET relation_label=?1, can_edit=?2, alert_enabled=?3 WHERE id=?4",
        params![rel, can_edit, alert_enabled, link_id],
    )
    .map_err(db_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_care_link_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(link_id): Path<i64>,
) -> ApiResult<serde_json::Value> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let row: Option<(i64, Option<i64>)> = conn
        .query_row(
            "SELECT patient_id, caregiver_id FROM care_links WHERE id = ?1",
            params![link_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    let Some((patient_id, caregiver_id)) = row else {
        return Err(api_error(StatusCode::NOT_FOUND, "Lien introuvable."));
    };
    if !auth.is_superadmin() && auth.user.id != patient_id && caregiver_id != Some(auth.user.id) {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès refusé."));
    }
    conn.execute("DELETE FROM care_links WHERE id = ?1", params![link_id])
        .map_err(db_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn list_alerts_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> ApiResult<Vec<LateAlertView>> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    let sql = if auth.is_superadmin() {
        "SELECT a.id, a.patient_id, p.display_name, p.phone, a.medication_id, m.name,
                m.dosage_label, m.photo_filename, a.scheduled_date, a.scheduled_time,
                a.delay_minutes, a.status, u.display_name, a.acknowledged_at, a.created_at
         FROM alerts a
         JOIN users p ON p.id = a.patient_id
         JOIN medications m ON m.id = a.medication_id
         LEFT JOIN users u ON u.id = a.acknowledged_by
         ORDER BY CASE WHEN a.status = 'active' THEN 0 WHEN a.status = 'acknowledged' THEN 1 ELSE 2 END,
                  a.created_at DESC
         LIMIT 100"
            .to_string()
    } else {
        "SELECT a.id, a.patient_id, p.display_name, p.phone, a.medication_id, m.name,
                m.dosage_label, m.photo_filename, a.scheduled_date, a.scheduled_time,
                a.delay_minutes, a.status, u.display_name, a.acknowledged_at, a.created_at
         FROM alerts a
         JOIN users p ON p.id = a.patient_id
         JOIN medications m ON m.id = a.medication_id
         LEFT JOIN users u ON u.id = a.acknowledged_by
         WHERE a.patient_id = ?1
            OR a.patient_id IN (
                SELECT patient_id FROM care_links
                WHERE (caregiver_id = ?1 OR lower(caregiver_email) = lower(?2)) AND status = 'active'
            )
         ORDER BY CASE WHEN a.status = 'active' THEN 0 WHEN a.status = 'acknowledged' THEN 1 ELSE 2 END,
                  a.created_at DESC
         LIMIT 100"
            .to_string()
    };

    let mut stmt = conn.prepare(&sql).map_err(db_err)?;
    let mapper = |r: &rusqlite::Row| -> rusqlite::Result<LateAlertView> {
        let photo_fn: String = r.get(7)?;
        Ok(LateAlertView {
            id: r.get(0)?,
            patient_id: r.get(1)?,
            patient_name: r.get(2)?,
            patient_phone: r.get(3)?,
            medication_id: r.get(4)?,
            medication_name: r.get(5)?,
            dosage_label: r.get(6)?,
            photo_url: if photo_fn.is_empty() {
                String::new()
            } else {
                format!("/api/photos/{photo_fn}")
            },
            scheduled_date: r.get(8)?,
            scheduled_time: r.get(9)?,
            delay_minutes: r.get(10)?,
            status: r.get(11)?,
            acknowledged_by_name: r.get(12)?,
            acknowledged_at: r.get(13)?,
            created_at: r.get(14)?,
        })
    };

    let alerts: Vec<LateAlertView> = if auth.is_superadmin() {
        stmt.query_map([], mapper).map_err(db_err)?.flatten().collect()
    } else {
        stmt.query_map(params![auth.user.id, auth.user.email], mapper)
            .map_err(db_err)?
            .flatten()
            .collect()
    };

    Ok(Json(alerts))
}

pub async fn acknowledge_alert_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(alert_id): Path<i64>,
) -> ApiResult<serde_json::Value> {
    let patient_id = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let pid: Option<i64> = conn
            .query_row("SELECT patient_id FROM alerts WHERE id = ?1", params![alert_id], |r| r.get(0))
            .ok();
        let Some(patient_id) = pid else {
            return Err(api_error(StatusCode::NOT_FOUND, "Alerte introuvable."));
        };
        let (can_view, _) = crate::db::patient_access(&conn, &auth.user, patient_id);
        if !can_view {
            return Err(api_error(StatusCode::FORBIDDEN, "Accès refusé."));
        }
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE alerts SET status = 'acknowledged', acknowledged_by = ?1, acknowledged_at = ?2, updated_at = ?2
             WHERE id = ?3 AND status = 'active'",
            params![auth.user.id, now, alert_id],
        )
        .map_err(db_err)?;
        patient_id
    };

    state.emit_event(
        "alert_updated",
        patient_id,
        json!({ "alert_id": alert_id, "status": "acknowledged", "by": auth.user.display_name }),
    );
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct ShareLinkRequest {
    pub patient_id: Option<i64>,
    #[serde(default)]
    pub regenerate: bool,
}

fn generate_share_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 18];
    OsRng.fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// Returns (or regenerates) a shareable link containing a token for a patient.
/// Anyone who clicks this link becomes an active caregiver for that patient.
pub async fn share_link_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<ShareLinkRequest>,
) -> ApiResult<serde_json::Value> {
    let target_patient_id = input.patient_id.unwrap_or(auth.user.id);
    let conn = state
        .db
        .lock()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    let (_, can_edit) = crate::db::patient_access(&conn, &auth.user, target_patient_id);
    if !can_edit {
        return Err(api_error(
            StatusCode::FORBIDDEN,
            "Vous n'avez pas la permission de partager l'accès à ce patient.",
        ));
    }

    let patient = load_user_by_id(&conn, target_patient_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;

    if input.regenerate {
        let _ = conn.execute(
            "DELETE FROM care_share_tokens WHERE patient_id = ?1",
            params![target_patient_id],
        );
    }

    let existing: Option<String> = conn
        .query_row(
            "SELECT token FROM care_share_tokens WHERE patient_id = ?1 ORDER BY created_at DESC LIMIT 1",
            params![target_patient_id],
            |r| r.get(0),
        )
        .ok();

    let token = match existing {
        Some(t) if !t.is_empty() => t,
        _ => {
            let t = generate_share_token();
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO care_share_tokens (token, patient_id, created_by, can_edit, alert_enabled, created_at)
                 VALUES (?1, ?2, ?3, 1, 1, ?4)",
                params![t, target_patient_id, auth.user.id, now],
            )
            .map_err(db_err)?;
            t
        }
    };

    let url = format!(
        "{}/?follow_token={}",
        state.public_base_url.trim_end_matches('/'),
        urlencoding::encode(&token)
    );

    Ok(Json(json!({
        "token": token,
        "url": url,
        "patient_id": patient.id,
        "patient_name": patient.display_name,
    })))
}

/// Public preview of a share link before login.
pub async fn get_share_info_handler(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<serde_json::Value> {
    let conn = state
        .db
        .lock()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT u.id, u.display_name
             FROM care_share_tokens t
             JOIN users u ON u.id = t.patient_id
             WHERE t.token = ?1",
            params![token.trim()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    let Some((patient_id, patient_name)) = row else {
        return Err(api_error(StatusCode::NOT_FOUND, "Lien d'invitation invalide ou expiré."));
    };

    Ok(Json(json!({
        "patient_id": patient_id,
        "patient_name": patient_name,
    })))
}

#[derive(Debug, Deserialize)]
pub struct AcceptShareLinkInput {
    pub token: String,
    #[serde(default)]
    pub relation_label: String,
}

/// Authenticated user accepts a share link and automatically becomes an active caregiver.
pub async fn accept_share_link_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<AcceptShareLinkInput>,
) -> ApiResult<serde_json::Value> {
    let conn = state
        .db
        .lock()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    let row: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT patient_id, can_edit, alert_enabled FROM care_share_tokens WHERE token = ?1",
            params![input.token.trim()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    let Some((patient_id, can_edit, alert_enabled)) = row else {
        return Err(api_error(StatusCode::NOT_FOUND, "Lien d'invitation invalide ou révoqué."));
    };

    let patient = load_user_by_id(&conn, patient_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;

    if patient.id == auth.user.id {
        return Ok(Json(json!({
            "ok": true,
            "already_owner": true,
            "patient_id": patient.id,
            "patient_name": patient.display_name,
        })));
    }

    let rel = if input.relation_label.trim().is_empty() {
        "Proche".to_string()
    } else {
        input.relation_label.trim().to_string()
    };
    let now = Utc::now().to_rfc3339();

    conn.execute(
        "INSERT INTO care_links
         (patient_id, caregiver_id, caregiver_email, relation_label, can_edit, alert_enabled, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7)
         ON CONFLICT(patient_id, caregiver_email) DO UPDATE SET
            caregiver_id = excluded.caregiver_id,
            status = 'active'",
        params![patient.id, auth.user.id, auth.user.email, rel, can_edit, alert_enabled, now],
    )
    .map_err(db_err)?;

    Ok(Json(json!({
        "ok": true,
        "patient_id": patient.id,
        "patient_name": patient.display_name,
    })))
}

