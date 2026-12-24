use std::collections::HashMap;

use axum::{
    body::Body,
    extract::{Multipart, Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::json;

use crate::{
    auth::{api_error, db_err, ApiResult, AuthUser},
    db::{load_user_by_id, patient_access, user_to_summary, AppState},
    models::{
        ConfirmDoseInput, DailyScheduleResponse, DoseSlot, Medication, MedicationInput,
        UndoDoseInput, UpcomingAlarmItem, User,
    },
};

pub fn parse_tz(tz_str: &str) -> Tz {
    tz_str
        .parse::<Tz>()
        .unwrap_or(chrono_tz::Africa::Tunis)
}

fn period_for_time(time_str: &str) -> String {
    let hour: u32 = time_str
        .split(':')
        .next()
        .and_then(|h| h.parse().ok())
        .unwrap_or(8);
    if hour < 11 {
        "morning".to_string()
    } else if hour < 14 {
        "midday".to_string()
    } else if hour < 18 {
        "afternoon".to_string()
    } else {
        "evening".to_string()
    }
}

fn normalize_times(times: &[String]) -> Vec<String> {
    let mut out: Vec<String> = times
        .iter()
        .filter_map(|t| {
            let trimmed = t.trim();
            let parts: Vec<&str> = trimmed.split(':').collect();
            if parts.len() != 2 {
                return None;
            }
            let h: u32 = parts[0].parse().ok()?;
            let m: u32 = parts[1].parse().ok()?;
            if h < 24 && m < 60 {
                Some(format!("{h:02}:{m:02}"))
            } else {
                None
            }
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

fn map_medication(r: &rusqlite::Row) -> rusqlite::Result<Medication> {
    let photo_filename: String = r.get(9)?;
    let times_json: String = r.get(10)?;
    let days_json: String = r.get(11)?;
    let photo_url = if photo_filename.trim().is_empty() {
        String::new()
    } else {
        format!("/api/photos/{photo_filename}")
    };
    Ok(Medication {
        id: r.get(0)?,
        patient_id: r.get(1)?,
        name: r.get(2)?,
        dosage_label: r.get(3)?,
        quantity: r.get(4)?,
        unit: r.get(5)?,
        instructions: r.get(6)?,
        color_tag: r.get(7)?,
        pill_shape: r.get(8)?,
        photo_url,
        schedule_times: serde_json::from_str(&times_json).unwrap_or_default(),
        days_of_week: serde_json::from_str(&days_json).unwrap_or_else(|_| vec![1, 2, 3, 4, 5, 6, 7]),
        grace_minutes: r.get(12)?,
        active: r.get::<_, i64>(13)? != 0,
        stock_remaining: r.get(14)?,
        notes: r.get(15)?,
        created_by: r.get(16)?,
        created_at: r.get(17)?,
        updated_at: r.get(18)?,
    })
}

const MED_SELECT: &str = "SELECT id, patient_id, name, dosage_label, quantity, unit, instructions,
    color_tag, pill_shape, photo_filename, schedule_times_json, days_of_week_json,
    grace_minutes, active, stock_remaining, notes, created_by, created_at, updated_at
    FROM medications";

pub fn load_patient_medications(conn: &Connection, patient_id: i64) -> Result<Vec<Medication>, String> {
    let mut stmt = conn
        .prepare(&format!("{MED_SELECT} WHERE patient_id = ?1 ORDER BY active DESC, id ASC"))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![patient_id], map_medication)
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

pub fn load_medication_by_id(conn: &Connection, id: i64) -> Result<Option<Medication>, String> {
    conn.query_row(&format!("{MED_SELECT} WHERE id = ?1"), params![id], map_medication)
        .optional()
        .map_err(|e| e.to_string())
}

struct DoseLogRow {
    id: i64,
    medication_id: i64,
    scheduled_time: String,
    status: String,
    taken_at: Option<String>,
    delay_minutes: Option<i64>,
    confirmed_by: Option<i64>,
    confirmed_by_name: Option<String>,
    note: String,
}

/// Computes the complete schedule for a patient on a given local date (YYYY-MM-DD).
pub fn build_daily_schedule(
    conn: &Connection,
    patient: &User,
    date_opt: Option<&str>,
    can_edit: bool,
) -> Result<DailyScheduleResponse, String> {
    let tz = parse_tz(&patient.timezone);
    let now_local = Utc::now().with_timezone(&tz);
    let target_date = date_opt
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or_else(|| now_local.date_naive());
    let date_str = target_date.format("%Y-%m-%d").to_string();
    let weekday_num = target_date.weekday().number_from_monday() as i32; // 1..7

    let meds = load_patient_medications(conn, patient.id)?;

    // Load all logs for this patient & date
    let mut log_map: HashMap<(i64, String), DoseLogRow> = HashMap::new();
    let mut stmt = conn
        .prepare(
            "SELECT d.id, d.medication_id, d.scheduled_time, d.status, d.taken_at, d.delay_minutes,
                    d.confirmed_by, u.display_name, d.note
             FROM dose_logs d
             LEFT JOIN users u ON u.id = d.confirmed_by
             WHERE d.patient_id = ?1 AND d.scheduled_date = ?2",
        )
        .map_err(|e| e.to_string())?;
    if let Ok(rows) = stmt.query_map(params![patient.id, date_str], |r| {
        Ok(DoseLogRow {
            id: r.get(0)?,
            medication_id: r.get(1)?,
            scheduled_time: r.get(2)?,
            status: r.get(3)?,
            taken_at: r.get(4)?,
            delay_minutes: r.get(5)?,
            confirmed_by: r.get(6)?,
            confirmed_by_name: r.get(7)?,
            note: r.get(8)?,
        })
    }) {
        for row in rows.flatten() {
            log_map.insert((row.medication_id, row.scheduled_time.clone()), row);
        }
    }

    let mut slots: Vec<DoseSlot> = Vec::new();
    let now_naive = now_local.naive_local();

    for med in meds.into_iter().filter(|m| m.active) {
        if !med.days_of_week.is_empty() && !med.days_of_week.contains(&weekday_num) {
            continue;
        }
        let grace = if med.grace_minutes > 0 {
            med.grace_minutes
        } else {
            patient.default_grace_minutes
        };
        for time_str in &med.schedule_times {
            let Ok(sched_t) = NaiveTime::parse_from_str(time_str, "%H:%M") else {
                continue;
            };
            let sched_dt = NaiveDateTime::new(target_date, sched_t);
            let minutes_delta = (now_naive - sched_dt).num_minutes(); // >0 late, <0 upcoming

            let log = log_map.remove(&(med.id, time_str.clone()));
            let (status, log_id, taken_at, delay_minutes, confirmed_by, confirmed_by_name, note) =
                if let Some(l) = log {
                    (
                        l.status,
                        Some(l.id),
                        l.taken_at,
                        l.delay_minutes,
                        l.confirmed_by,
                        l.confirmed_by_name,
                        l.note,
                    )
                } else if minutes_delta >= grace {
                    ("overdue".to_string(), None, None, None, None, None, String::new())
                } else if minutes_delta >= -15 {
                    ("due_now".to_string(), None, None, None, None, None, String::new())
                } else {
                    ("upcoming".to_string(), None, None, None, None, None, String::new())
                };

            slots.push(DoseSlot {
                slot_key: format!("{}:{}:{}", med.id, date_str, time_str),
                medication_id: med.id,
                patient_id: patient.id,
                medication_name: med.name.clone(),
                dosage_label: med.dosage_label.clone(),
                quantity: med.quantity,
                unit: med.unit.clone(),
                instructions: med.instructions.clone(),
                color_tag: med.color_tag.clone(),
                pill_shape: med.pill_shape.clone(),
                photo_url: med.photo_url.clone(),
                scheduled_date: date_str.clone(),
                scheduled_time: time_str.clone(),
                period: period_for_time(time_str),
                grace_minutes: grace,
                status,
                minutes_delta,
                log_id,
                taken_at,
                delay_minutes,
                confirmed_by,
                confirmed_by_name,
                note,
            });
        }
    }

    slots.sort_by(|a, b| {
        a.scheduled_time
            .cmp(&b.scheduled_time)
            .then_with(|| a.medication_name.cmp(&b.medication_name))
    });

    let total_count = slots.len();
    let taken_count = slots.iter().filter(|s| s.status == "taken").count();
    let overdue_count = slots.iter().filter(|s| s.status == "overdue").count();
    let due_now_count = slots.iter().filter(|s| s.status == "due_now").count();
    let skipped_count = slots.iter().filter(|s| s.status == "skipped").count();
    let adherence_pct = if total_count == 0 {
        100
    } else {
        ((taken_count as f64 / total_count as f64) * 100.0).round() as i64
    };

    // Urgent slot = oldest overdue slot, or else current due_now slot
    let urgent_slot = slots
        .iter()
        .find(|s| s.status == "overdue")
        .or_else(|| slots.iter().find(|s| s.status == "due_now"))
        .cloned();

    // Next upcoming slot (or due_now)
    let next_slot = slots
        .iter()
        .find(|s| s.status == "due_now" || s.status == "upcoming")
        .cloned();

    Ok(DailyScheduleResponse {
        patient: user_to_summary(patient),
        date: date_str,
        local_time: now_local.format("%H:%M").to_string(),
        timezone: patient.timezone.clone(),
        can_edit,
        slots,
        total_count,
        taken_count,
        overdue_count,
        due_now_count,
        skipped_count,
        adherence_pct,
        next_slot,
        urgent_slot,
    })
}

pub async fn list_medications_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
) -> ApiResult<Vec<Medication>> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
    if !can_view {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé à ce patient."));
    }
    let meds = load_patient_medications(&conn, patient_id).map_err(db_err)?;
    Ok(Json(meds))
}

pub async fn create_medication_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
    Json(input): Json<MedicationInput>,
) -> ApiResult<Medication> {
    if input.name.trim().is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Le nom du médicament est requis."));
    }
    let times = normalize_times(&input.schedule_times);
    if times.is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Ajoutez au moins un horaire valide (ex: 08:00).",
        ));
    }

    let med = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let (_, can_edit) = patient_access(&conn, &auth.user, patient_id);
        if !can_edit {
            return Err(api_error(
                StatusCode::FORBIDDEN,
                "Vous n'avez pas la permission de modifier les médicaments de ce patient.",
            ));
        }
        let now = Utc::now().to_rfc3339();
        let days = if input.days_of_week.is_empty() {
            vec![1, 2, 3, 4, 5, 6, 7]
        } else {
            input.days_of_week
        };
        let dosage = if input.dosage_label.trim().is_empty() {
            format!("{} {}", input.quantity, input.unit.trim())
        } else {
            input.dosage_label.trim().to_string()
        };
        conn.execute(
            "INSERT INTO medications (patient_id, name, dosage_label, quantity, unit, instructions,
                color_tag, pill_shape, schedule_times_json, days_of_week_json, grace_minutes,
                active, stock_remaining, notes, created_by, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)",
            params![
                patient_id,
                input.name.trim(),
                dosage,
                input.quantity,
                input.unit.trim(),
                input.instructions.trim(),
                input.color_tag.trim(),
                input.pill_shape.trim(),
                serde_json::to_string(&times).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&days).unwrap_or_else(|_| "[1,2,3,4,5,6,7]".into()),
                input.grace_minutes.clamp(3, 120),
                if input.active { 1 } else { 0 },
                input.stock_remaining,
                input.notes.trim(),
                auth.user.id,
                now
            ],
        )
        .map_err(db_err)?;
        let id = conn.last_insert_rowid();
        load_medication_by_id(&conn, id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::INTERNAL_SERVER_ERROR, "Médicament introuvable"))?
    };

    state.emit_event("medication_updated", patient_id, json!({ "medication_id": med.id }));
    Ok(Json(med))
}

pub async fn update_medication_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(med_id): Path<i64>,
    Json(input): Json<MedicationInput>,
) -> ApiResult<Medication> {
    if input.name.trim().is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Le nom du médicament est requis."));
    }
    let times = normalize_times(&input.schedule_times);
    if times.is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Ajoutez au moins un horaire valide (ex: 08:00).",
        ));
    }

    let med = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let existing = load_medication_by_id(&conn, med_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Médicament introuvable."))?;
        let (_, can_edit) = patient_access(&conn, &auth.user, existing.patient_id);
        if !can_edit {
            return Err(api_error(StatusCode::FORBIDDEN, "Modification non autorisée."));
        }
        let now = Utc::now().to_rfc3339();
        let days = if input.days_of_week.is_empty() {
            vec![1, 2, 3, 4, 5, 6, 7]
        } else {
            input.days_of_week
        };
        let dosage = if input.dosage_label.trim().is_empty() {
            format!("{} {}", input.quantity, input.unit.trim())
        } else {
            input.dosage_label.trim().to_string()
        };
        conn.execute(
            "UPDATE medications SET name=?1, dosage_label=?2, quantity=?3, unit=?4,
                instructions=?5, color_tag=?6, pill_shape=?7, schedule_times_json=?8,
                days_of_week_json=?9, grace_minutes=?10, active=?11, stock_remaining=?12,
                notes=?13, updated_at=?14
             WHERE id=?15",
            params![
                input.name.trim(),
                dosage,
                input.quantity,
                input.unit.trim(),
                input.instructions.trim(),
                input.color_tag.trim(),
                input.pill_shape.trim(),
                serde_json::to_string(&times).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&days).unwrap_or_else(|_| "[1,2,3,4,5,6,7]".into()),
                input.grace_minutes.clamp(3, 120),
                if input.active { 1 } else { 0 },
                input.stock_remaining,
                input.notes.trim(),
                now,
                med_id
            ],
        )
        .map_err(db_err)?;
        load_medication_by_id(&conn, med_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Médicament introuvable."))?
    };

    state.emit_event("medication_updated", med.patient_id, json!({ "medication_id": med.id }));
    Ok(Json(med))
}

pub async fn delete_medication_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(med_id): Path<i64>,
) -> ApiResult<serde_json::Value> {
    let patient_id = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let existing = load_medication_by_id(&conn, med_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Médicament introuvable."))?;
        let (_, can_edit) = patient_access(&conn, &auth.user, existing.patient_id);
        if !can_edit {
            return Err(api_error(StatusCode::FORBIDDEN, "Suppression non autorisée."));
        }
        conn.execute("DELETE FROM medications WHERE id = ?1", params![med_id])
            .map_err(db_err)?;
        existing.patient_id
    };
    state.emit_event("medication_updated", patient_id, json!({ "deleted_id": med_id }));
    Ok(Json(json!({ "ok": true })))
}

pub async fn upload_medication_photo_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(med_id): Path<i64>,
    mut multipart: Multipart,
) -> ApiResult<serde_json::Value> {
    let patient_id = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let existing = load_medication_by_id(&conn, med_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Médicament introuvable."))?;
        let (_, can_edit) = patient_access(&conn, &auth.user, existing.patient_id);
        if !can_edit {
            return Err(api_error(StatusCode::FORBIDDEN, "Modification non autorisée."));
        }
        existing.patient_id
    };

    let mut file_bytes: Option<Vec<u8>> = None;
    let mut ext = "jpg".to_string();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("Erreur upload: {e}")))?
    {
        if field.name() == Some("photo") || field.name() == Some("file") {
            let ct = field.content_type().unwrap_or("image/jpeg").to_lowercase();
            ext = if ct.contains("png") {
                "png".to_string()
            } else if ct.contains("webp") {
                "webp".to_string()
            } else {
                "jpg".to_string()
            };
            let data = field
                .bytes()
                .await
                .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("Lecture image: {e}")))?;
            if data.len() > 8 * 1024 * 1024 {
                return Err(api_error(StatusCode::PAYLOAD_TOO_LARGE, "Photo trop grande (max 8 Mo)."));
            }
            file_bytes = Some(data.to_vec());
            break;
        }
    }

    let Some(bytes) = file_bytes else {
        return Err(api_error(StatusCode::BAD_REQUEST, "Aucun fichier image reçu (champ 'photo')."));
    };

    std::fs::create_dir_all(&state.photos_dir)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut rnd = [0u8; 6];
    OsRng.fill_bytes(&mut rnd);
    let hex: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
    let filename = format!("med_{med_id}_{hex}.{ext}");
    let full_path = state.photos_dir.join(&filename);
    std::fs::write(&full_path, &bytes)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        conn.execute(
            "UPDATE medications SET photo_filename = ?1, updated_at = ?2 WHERE id = ?3",
            params![filename, Utc::now().to_rfc3339(), med_id],
        )
        .map_err(db_err)?;
    }

    let photo_url = format!("/api/photos/{filename}");
    state.emit_event(
        "medication_updated",
        patient_id,
        json!({ "medication_id": med_id, "photo_url": photo_url }),
    );
    Ok(Json(json!({ "ok": true, "photo_url": photo_url })))
}

pub async fn serve_photo_handler(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Response {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = state.photos_dir.join(&filename);
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = if filename.ends_with(".png") {
        "image/png"
    } else if filename.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "public, max-age=604800")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[derive(Debug, Deserialize)]
pub struct ScheduleQuery {
    pub date: Option<String>,
}

pub async fn get_daily_schedule_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
    Query(q): Query<ScheduleQuery>,
) -> ApiResult<DailyScheduleResponse> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let (can_view, can_edit) = patient_access(&conn, &auth.user, patient_id);
    if !can_view {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé à ce suivi."));
    }
    let patient = load_user_by_id(&conn, patient_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;
    let resp = build_daily_schedule(&conn, &patient, q.date.as_deref(), can_edit).map_err(db_err)?;
    Ok(Json(resp))
}

/// Returns the next 7 days of exact medication alarms for Android native LocalNotifications.
pub async fn get_upcoming_alarms_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
) -> ApiResult<Vec<UpcomingAlarmItem>> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
    if !can_view {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé."));
    }
    let patient = load_user_by_id(&conn, patient_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;
    let meds = load_patient_medications(&conn, patient_id).map_err(db_err)?;

    let tz = parse_tz(&patient.timezone);
    let now_utc = Utc::now();
    let today_local = now_utc.with_timezone(&tz).date_naive();

    let mut items: Vec<UpcomingAlarmItem> = Vec::new();
    for day_offset in 0..7 {
        let d = today_local + Duration::days(day_offset);
        let wd = d.weekday().number_from_monday() as i32;
        let d_str = d.format("%Y-%m-%d").to_string();

        for med in meds.iter().filter(|m| m.active) {
            if !med.days_of_week.is_empty() && !med.days_of_week.contains(&wd) {
                continue;
            }
            for t_str in &med.schedule_times {
                let Ok(t) = NaiveTime::parse_from_str(t_str, "%H:%M") else {
                    continue;
                };
                let naive_dt = NaiveDateTime::new(d, t);
                let Some(local_dt) = tz.from_local_datetime(&naive_dt).earliest() else {
                    continue;
                };
                let utc_dt = local_dt.with_timezone(&Utc);
                if utc_dt <= now_utc {
                    continue;
                }
                // Deterministic 31-bit Android notification ID per (med_id, day_of_year, hhmm)
                let hhmm = (t.hour() * 100 + t.minute()) as i64;
                let nid = (((med.id % 500) * 1_000_000)
                    + ((d.ordinal() as i64 % 366) * 10_000)
                    + hhmm) as i32;

                items.push(UpcomingAlarmItem {
                    notification_id: nid.abs(),
                    medication_id: med.id,
                    medication_name: med.name.clone(),
                    dosage_label: med.dosage_label.clone(),
                    quantity: med.quantity,
                    unit: med.unit.clone(),
                    instructions: med.instructions.clone(),
                    photo_url: med.photo_url.clone(),
                    scheduled_date: d_str.clone(),
                    scheduled_time: t_str.clone(),
                    fire_at_iso: utc_dt.to_rfc3339(),
                    fire_at_ms: utc_dt.timestamp_millis(),
                    grace_minutes: med.grace_minutes,
                });
            }
        }
    }

    items.sort_by_key(|i| i.fire_at_ms);
    items.truncate(60); // Android safe pending alarm cap
    Ok(Json(items))
}

pub async fn confirm_dose_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<ConfirmDoseInput>,
) -> ApiResult<serde_json::Value> {
    let status = if input.status == "skipped" { "skipped" } else { "taken" };

    let (patient_id, delay_minutes, med_name) = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let med = load_medication_by_id(&conn, input.medication_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Médicament introuvable."))?;

        let (can_view, _) = patient_access(&conn, &auth.user, med.patient_id);
        if !can_view {
            return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé."));
        }
        let patient = load_user_by_id(&conn, med.patient_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;

        let tz = parse_tz(&patient.timezone);
        let now_utc = Utc::now();
        let now_local = now_utc.with_timezone(&tz).naive_local();

        let delay_min = NaiveDate::parse_from_str(&input.scheduled_date, "%Y-%m-%d")
            .ok()
            .and_then(|d| {
                NaiveTime::parse_from_str(&input.scheduled_time, "%H:%M")
                    .ok()
                    .map(|t| (now_local - NaiveDateTime::new(d, t)).num_minutes())
            })
            .unwrap_or(0);

        let now_iso = now_utc.to_rfc3339();
        let already_taken: Option<String> = conn
            .query_row(
                "SELECT status FROM dose_logs WHERE medication_id=?1 AND scheduled_date=?2 AND scheduled_time=?3",
                params![med.id, input.scheduled_date, input.scheduled_time],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;

        conn.execute(
            "INSERT INTO dose_logs
             (medication_id, patient_id, scheduled_date, scheduled_time, status, taken_at,
              delay_minutes, confirmed_by, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(medication_id, scheduled_date, scheduled_time) DO UPDATE SET
                status = excluded.status,
                taken_at = excluded.taken_at,
                delay_minutes = excluded.delay_minutes,
                confirmed_by = excluded.confirmed_by,
                note = excluded.note",
            params![
                med.id,
                med.patient_id,
                input.scheduled_date,
                input.scheduled_time,
                status,
                now_iso,
                delay_min,
                auth.user.id,
                input.note.trim(),
                now_iso
            ],
        )
        .map_err(db_err)?;

        // Decrement stock if newly marked taken
        if status == "taken" && already_taken.as_deref() != Some("taken") {
            let _ = conn.execute(
                "UPDATE medications SET stock_remaining = MAX(0, stock_remaining - 1)
                 WHERE id = ?1 AND stock_remaining IS NOT NULL",
                params![med.id],
            );
        }

        // Auto-resolve any active late alert for this slot!
        let _ = conn.execute(
            "UPDATE alerts SET status = 'resolved', updated_at = ?1
             WHERE medication_id = ?2 AND scheduled_date = ?3 AND scheduled_time = ?4
               AND status != 'resolved'",
            params![now_iso, med.id, input.scheduled_date, input.scheduled_time],
        );

        (med.patient_id, delay_min, med.name)
    };

    state.emit_event(
        "dose_updated",
        patient_id,
        json!({
            "medication_id": input.medication_id,
            "medication_name": med_name,
            "scheduled_date": input.scheduled_date,
            "scheduled_time": input.scheduled_time,
            "status": status,
            "delay_minutes": delay_minutes,
            "confirmed_by": auth.user.display_name,
        }),
    );

    Ok(Json(json!({
        "ok": true,
        "status": status,
        "delay_minutes": delay_minutes,
    })))
}

pub async fn undo_dose_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<UndoDoseInput>,
) -> ApiResult<serde_json::Value> {
    let patient_id = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let med = load_medication_by_id(&conn, input.medication_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Médicament introuvable."))?;
        let (can_view, _) = patient_access(&conn, &auth.user, med.patient_id);
        if !can_view {
            return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé."));
        }
        conn.execute(
            "DELETE FROM dose_logs WHERE medication_id=?1 AND scheduled_date=?2 AND scheduled_time=?3",
            params![input.medication_id, input.scheduled_date, input.scheduled_time],
        )
        .map_err(db_err)?;
        med.patient_id
    };

    state.emit_event("dose_updated", patient_id, json!({ "undone": true }));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    #[serde(default = "default_days_q")]
    pub days: i64,
}
fn default_days_q() -> i64 {
    14
}

pub async fn get_patient_history_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<serde_json::Value> {
    let days = q.days.clamp(1, 90);
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
    if !can_view {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé."));
    }
    let patient = load_user_by_id(&conn, patient_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;

    let tz = parse_tz(&patient.timezone);
    let today = Utc::now().with_timezone(&tz).date_naive();
    let start_date = (today - Duration::days(days - 1))
        .format("%Y-%m-%d")
        .to_string();

    let mut stmt = conn
        .prepare(
            "SELECT d.id, d.medication_id, m.name, m.dosage_label, m.color_tag,
                    d.scheduled_date, d.scheduled_time, d.status, d.taken_at, d.delay_minutes,
                    u.display_name, d.note
             FROM dose_logs d
             JOIN medications m ON m.id = d.medication_id
             LEFT JOIN users u ON u.id = d.confirmed_by
             WHERE d.patient_id = ?1 AND d.scheduled_date >= ?2
             ORDER BY d.scheduled_date DESC, d.scheduled_time DESC
             LIMIT 500",
        )
        .map_err(db_err)?;

    let logs: Vec<serde_json::Value> = stmt
        .query_map(params![patient_id, start_date], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "medication_id": r.get::<_, i64>(1)?,
                "medication_name": r.get::<_, String>(2)?,
                "dosage_label": r.get::<_, String>(3)?,
                "color_tag": r.get::<_, String>(4)?,
                "scheduled_date": r.get::<_, String>(5)?,
                "scheduled_time": r.get::<_, String>(6)?,
                "status": r.get::<_, String>(7)?,
                "taken_at": r.get::<_, Option<String>>(8)?,
                "delay_minutes": r.get::<_, Option<i64>>(9)?,
                "confirmed_by_name": r.get::<_, Option<String>>(10)?,
                "note": r.get::<_, String>(11)?,
            }))
        })
        .map_err(db_err)?
        .flatten()
        .collect();

    let taken_delays: Vec<i64> = logs
        .iter()
        .filter(|l| l["status"] == "taken")
        .filter_map(|l| l["delay_minutes"].as_i64())
        .collect();
    let taken_total = taken_delays.len();
    let on_time_count = taken_delays.iter().filter(|&&d| d.abs() <= 15).count();
    let avg_delay = if taken_total == 0 {
        0
    } else {
        (taken_delays.iter().sum::<i64>() as f64 / taken_total as f64).round() as i64
    };
    let on_time_pct = if taken_total == 0 {
        100
    } else {
        ((on_time_count as f64 / taken_total as f64) * 100.0).round() as i64
    };

    let mut sym_stmt = conn
        .prepare(
            "SELECT s.id, s.state, s.note, u.display_name, s.created_at
             FROM symptom_logs s
             LEFT JOIN users u ON u.id = s.created_by
             WHERE s.patient_id = ?1
             ORDER BY s.created_at DESC
             LIMIT 100",
        )
        .map_err(db_err)?;
    let symptoms: Vec<serde_json::Value> = sym_stmt
        .query_map(params![patient_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "state": r.get::<_, String>(1)?,
                "note": r.get::<_, String>(2)?,
                "created_by_name": r.get::<_, Option<String>>(3)?,
                "created_at": r.get::<_, String>(4)?,
            }))
        })
        .map_err(db_err)?
        .flatten()
        .collect();

    Ok(Json(json!({
        "patient": user_to_summary(&patient),
        "days": days,
        "taken_count": taken_total,
        "on_time_count": on_time_count,
        "on_time_pct": on_time_pct,
        "avg_delay_minutes": avg_delay,
        "logs": logs,
        "symptoms": symptoms,
    })))
}

#[derive(Debug, Deserialize)]
pub struct SymptomInput {
    pub state: String, // "good" | "off" | "tremor"
    #[serde(default)]
    pub note: String,
}

pub async fn list_symptoms_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
) -> ApiResult<Vec<serde_json::Value>> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
    if !can_view {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé."));
    }
    let mut stmt = conn
        .prepare(
            "SELECT s.id, s.state, s.note, u.display_name, s.created_at
             FROM symptom_logs s
             LEFT JOIN users u ON u.id = s.created_by
             WHERE s.patient_id = ?1
             ORDER BY s.created_at DESC
             LIMIT 30",
        )
        .map_err(db_err)?;
    let rows: Vec<serde_json::Value> = stmt
        .query_map(params![patient_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "state": r.get::<_, String>(1)?,
                "note": r.get::<_, String>(2)?,
                "created_by_name": r.get::<_, Option<String>>(3)?,
                "created_at": r.get::<_, String>(4)?,
            }))
        })
        .map_err(db_err)?
        .flatten()
        .collect();
    Ok(Json(rows))
}

pub async fn log_symptom_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
    Json(input): Json<SymptomInput>,
) -> ApiResult<serde_json::Value> {
    let st = match input.state.trim() {
        "good" | "off" | "tremor" => input.state.trim().to_string(),
        _ => return Err(api_error(StatusCode::BAD_REQUEST, "État invalide (good | off | tremor).")),
    };
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
    if !can_view {
        return Err(api_error(StatusCode::FORBIDDEN, "Accès non autorisé."));
    }
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO symptom_logs (patient_id, state, note, created_by, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![patient_id, st, input.note.trim(), auth.user.id, now],
    )
    .map_err(db_err)?;
    let id = conn.last_insert_rowid();
    Ok(Json(json!({ "ok": true, "id": id, "state": st, "created_at": now })))
}

