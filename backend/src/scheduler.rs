use axum::{extract::State, http::StatusCode, Json};
use chrono::{Datelike, NaiveDateTime, NaiveTime, Utc};
use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::{
    auth::{api_error, ApiResult, AuthUser},
    db::{load_all_users, AppState},
    meds::{load_patient_medications, parse_tz},
    webpush::send_push_to_users,
};

struct NewAlertToNotify {
    alert_id: i64,
    patient_id: i64,
    patient_name: String,
    patient_phone: String,
    medication_id: i64,
    medication_name: String,
    dosage_label: String,
    scheduled_date: String,
    scheduled_time: String,
    delay_minutes: i64,
    recipient_user_ids: Vec<i64>,
}

/// Runs every 30 seconds in the background to:
/// 1) Send exact-time Web Push reminders to patients (0..2 min of scheduled time)
/// 2) Detect overdue doses past grace period and alert caregivers + super-admins.
pub fn spawn_alert_scheduler(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        let mut sent_patient_reminders: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        loop {
            interval.tick().await;
            let due_now_reminders = scan_due_now_reminders(&state, &mut sent_patient_reminders);
            for (patient_id, payload) in due_now_reminders {
                let _ = send_push_to_users(&state, &[patient_id], &payload).await;
            }
            if sent_patient_reminders.len() > 2000 {
                sent_patient_reminders.clear();
            }

            let to_notify = scan_overdue_doses(&state);
            for item in to_notify {
                state.emit_event(
                    "late_alert",
                    item.patient_id,
                    json!({
                        "alert_id": item.alert_id,
                        "patient_id": item.patient_id,
                        "patient_name": item.patient_name,
                        "patient_phone": item.patient_phone,
                        "medication_id": item.medication_id,
                        "medication_name": item.medication_name,
                        "dosage_label": item.dosage_label,
                        "scheduled_date": item.scheduled_date,
                        "scheduled_time": item.scheduled_time,
                        "delay_minutes": item.delay_minutes,
                    }),
                );

                let push_payload = json!({
                    "title": format!("⚠️ Retard médicament — {}", item.patient_name),
                    "body": format!(
                        "{} ({}) prévu à {} (+{} min de retard). Appelez-le pour vérifier la prise.",
                        item.medication_name, item.dosage_label, item.scheduled_time, item.delay_minutes
                    ),
                    "tag": format!("meds-late-{}", item.alert_id),
                    "url": format!("/?tab=care&patient={}", item.patient_id),
                    "phone": item.patient_phone,
                    "urgency": "high",
                    "alert_id": item.alert_id,
                });

                let _ = send_push_to_users(&state, &item.recipient_user_ids, &push_payload).await;
            }
        }
    });
}

fn scan_due_now_reminders(
    state: &AppState,
    sent_keys: &mut std::collections::HashSet<String>,
) -> Vec<(i64, serde_json::Value)> {
    let mut out = Vec::new();
    let Ok(conn) = state.db.lock() else {
        return out;
    };
    let Ok(users) = load_all_users(&conn) else {
        return out;
    };
    let now_utc = Utc::now();

    for patient in &users {
        let Ok(meds) = load_patient_medications(&conn, patient.id) else {
            continue;
        };
        if meds.is_empty() {
            continue;
        }
        let tz = parse_tz(&patient.timezone);
        let now_local = now_utc.with_timezone(&tz);
        let today = now_local.date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let wd = today.weekday().number_from_monday() as i32;
        let now_naive = now_local.naive_local();

        for med in meds.into_iter().filter(|m| m.active) {
            if !med.days_of_week.is_empty() && !med.days_of_week.contains(&wd) {
                continue;
            }
            for time_str in &med.schedule_times {
                let Ok(t) = NaiveTime::parse_from_str(time_str, "%H:%M") else {
                    continue;
                };
                let sched_dt = NaiveDateTime::new(today, t);
                let delta = (now_naive - sched_dt).num_minutes();
                if !(0..=2).contains(&delta) {
                    continue;
                }
                let key = format!("{}:{}:{}", med.id, today_str, time_str);
                if sent_keys.contains(&key) {
                    continue;
                }
                let has_log: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM dose_logs WHERE medication_id = ?1 AND scheduled_date = ?2 AND scheduled_time = ?3",
                        params![med.id, today_str, time_str],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()
                    .flatten();
                if has_log.is_some() {
                    continue;
                }
                sent_keys.insert(key.clone());
                let title = if patient.language == "ar" {
                    format!("💊 حان وقت الدواء ({time_str}) — {}", med.name)
                } else {
                    format!("💊 Médicament {time_str} — {}", med.name)
                };
                let body = if med.instructions.is_empty() {
                    med.dosage_label.clone()
                } else {
                    format!("{} · {}", med.dosage_label, med.instructions)
                };
                out.push((
                    patient.id,
                    json!({
                        "title": title,
                        "body": body,
                        "tag": format!("meds-due-{key}"),
                        "url": "/",
                        "urgency": "high",
                    }),
                ));
            }
        }
    }
    out
}

fn scan_overdue_doses(state: &AppState) -> Vec<NewAlertToNotify> {
    let mut newly_created = Vec::new();
    let Ok(conn) = state.db.lock() else {
        return newly_created;
    };
    let Ok(users) = load_all_users(&conn) else {
        return newly_created;
    };

    let now_utc = Utc::now();
    let now_iso = now_utc.to_rfc3339();

    for patient in &users {
        let Ok(meds) = load_patient_medications(&conn, patient.id) else {
            continue;
        };
        if meds.is_empty() {
            continue;
        }
        let tz = parse_tz(&patient.timezone);
        let now_local = now_utc.with_timezone(&tz);
        let today = now_local.date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let wd = today.weekday().number_from_monday() as i32;
        let now_naive = now_local.naive_local();

        for med in meds.into_iter().filter(|m| m.active) {
            if !med.days_of_week.is_empty() && !med.days_of_week.contains(&wd) {
                continue;
            }
            let grace = if med.grace_minutes > 0 {
                med.grace_minutes
            } else {
                patient.default_grace_minutes
            };

            for time_str in &med.schedule_times {
                let Ok(t) = NaiveTime::parse_from_str(time_str, "%H:%M") else {
                    continue;
                };
                let sched_dt = NaiveDateTime::new(today, t);
                let delay_min = (now_naive - sched_dt).num_minutes();

                // Trigger if past grace period and within 6 hours of scheduled time
                if delay_min < grace || delay_min > 360 {
                    continue;
                }

                // Already taken or skipped?
                let has_log: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM dose_logs
                         WHERE medication_id = ?1 AND scheduled_date = ?2 AND scheduled_time = ?3",
                        params![med.id, today_str, time_str],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()
                    .flatten();
                if has_log.is_some() {
                    continue;
                }

                // Already alerted? Update delay_minutes live if still active
                let existing_alert: Option<(i64, String)> = conn
                    .query_row(
                        "SELECT id, status FROM alerts
                         WHERE medication_id = ?1 AND scheduled_date = ?2 AND scheduled_time = ?3",
                        params![med.id, today_str, time_str],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .ok()
                    .flatten();

                if let Some((aid, st)) = existing_alert {
                    if st == "active" {
                        let _ = conn.execute(
                            "UPDATE alerts SET delay_minutes = ?1, updated_at = ?2 WHERE id = ?3",
                            params![delay_min, now_iso, aid],
                        );
                    }
                    continue;
                }

                // Create new alert
                if conn
                    .execute(
                        "INSERT INTO alerts
                         (patient_id, medication_id, scheduled_date, scheduled_time, delay_minutes, status, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?6)",
                        params![patient.id, med.id, today_str, time_str, delay_min, now_iso],
                    )
                    .is_ok()
                {
                    let alert_id = conn.last_insert_rowid();
                    let mut recipients: Vec<i64> = Vec::new();
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT caregiver_id FROM care_links
                         WHERE patient_id = ?1 AND status = 'active' AND alert_enabled = 1
                           AND caregiver_id IS NOT NULL",
                    ) {
                        if let Ok(rows) = stmt.query_map(params![patient.id], |r| r.get::<_, i64>(0)) {
                            for uid in rows.flatten() {
                                recipients.push(uid);
                            }
                        }
                    }
                    // Also include super-admins who have push subscriptions
                    for u in &users {
                        if u.is_superadmin() && u.id != patient.id && !recipients.contains(&u.id) {
                            recipients.push(u.id);
                        }
                    }

                    newly_created.push(NewAlertToNotify {
                        alert_id,
                        patient_id: patient.id,
                        patient_name: patient.display_name.clone(),
                        patient_phone: patient.phone.clone(),
                        medication_id: med.id,
                        medication_name: med.name.clone(),
                        dosage_label: med.dosage_label.clone(),
                        scheduled_date: today_str.clone(),
                        scheduled_time: time_str.clone(),
                        delay_minutes: delay_min,
                        recipient_user_ids: recipients,
                    });
                }
            }
        }
    }

    newly_created
}

/// Polled by the autonomous Android Push Service (every 25s) to deliver:
/// 1) Exact-time medication reminders for the signed-in patient (within 0..10 min of scheduled time)
/// 2) Active caregiver late alerts for followed patients (with direct call phone number)
pub async fn pending_notifications_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> ApiResult<serde_json::Value> {
    let conn = state
        .db
        .lock()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    let mut out: Vec<serde_json::Value> = Vec::new();
    let now_utc = Utc::now();
    let patient = &auth.user;

    // 1. Patient's own due/recently-due medications (0..10 min window, not yet taken/skipped)
    if let Ok(meds) = load_patient_medications(&conn, patient.id) {
        let tz = parse_tz(&patient.timezone);
        let now_local = now_utc.with_timezone(&tz);
        let today = now_local.date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let wd = today.weekday().number_from_monday() as i32;
        let now_naive = now_local.naive_local();

        for med in meds.into_iter().filter(|m| m.active) {
            if !med.days_of_week.is_empty() && !med.days_of_week.contains(&wd) {
                continue;
            }
            for time_str in &med.schedule_times {
                let Ok(t) = NaiveTime::parse_from_str(time_str, "%H:%M") else {
                    continue;
                };
                let sched_dt = NaiveDateTime::new(today, t);
                let delta = (now_naive - sched_dt).num_minutes();
                if !(0..=10).contains(&delta) {
                    continue;
                }
                let has_log: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM dose_logs WHERE medication_id = ?1 AND scheduled_date = ?2 AND scheduled_time = ?3",
                        params![med.id, today_str, time_str],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()
                    .flatten();
                if has_log.is_some() {
                    continue;
                }

                let notif_key = format!("dose:{}:{}:{}", med.id, today_str, time_str);
                let title = if patient.language == "ar" {
                    format!("💊 حان وقت الدواء ({time_str}) — {}", med.name)
                } else {
                    format!("💊 Médicament {time_str} — {}", med.name)
                };
                let body = if med.instructions.is_empty() {
                    med.dosage_label.clone()
                } else {
                    format!("{} · {}", med.dosage_label, med.instructions)
                };
                let notif_id = ((med.id % 500) * 1000 + delta + 10_000) as i64;
                out.push(json!({
                    "notif_key": notif_key,
                    "notif_id": notif_id,
                    "kind": "dose_due",
                    "title": title,
                    "body": body,
                    "medication_id": med.id,
                    "scheduled_date": today_str,
                    "scheduled_time": time_str,
                    "phone": "",
                    "photo_url": med.photo_url,
                }));
            }
        }
    }

    // 2. Active late alerts for patients this user follows (or all if super-admin)
    let alert_sql = if auth.is_superadmin() {
        "SELECT a.id, p.display_name, p.phone, a.medication_id, m.name, m.dosage_label,
                a.scheduled_date, a.scheduled_time, a.delay_minutes, m.photo_filename
         FROM alerts a
         JOIN users p ON p.id = a.patient_id
         JOIN medications m ON m.id = a.medication_id
         WHERE a.status = 'active' AND a.patient_id != ?1
         ORDER BY a.created_at DESC LIMIT 20"
    } else {
        "SELECT a.id, p.display_name, p.phone, a.medication_id, m.name, m.dosage_label,
                a.scheduled_date, a.scheduled_time, a.delay_minutes, m.photo_filename
         FROM alerts a
         JOIN users p ON p.id = a.patient_id
         JOIN medications m ON m.id = a.medication_id
         WHERE a.status = 'active' AND a.patient_id IN (
            SELECT patient_id FROM care_links
            WHERE (caregiver_id = ?1 OR lower(caregiver_email) = lower(?2))
              AND status = 'active' AND alert_enabled = 1
         )
         ORDER BY a.created_at DESC LIMIT 20"
    };

    if let Ok(mut stmt) = conn.prepare(alert_sql) {
        let mapper = |r: &rusqlite::Row| -> rusqlite::Result<serde_json::Value> {
            let aid: i64 = r.get(0)?;
            let pname: String = r.get(1)?;
            let pphone: String = r.get(2)?;
            let med_id: i64 = r.get(3)?;
            let mname: String = r.get(4)?;
            let dosage: String = r.get(5)?;
            let sdate: String = r.get(6)?;
            let stime: String = r.get(7)?;
            let delay: i64 = r.get(8)?;
            let photo_fn: String = r.get(9)?;
            let photo_url = if photo_fn.is_empty() {
                String::new()
            } else {
                format!("/api/photos/{photo_fn}")
            };
            Ok(json!({
                "notif_key": format!("alert:{aid}"),
                "notif_id": 500_000 + (aid % 400_000),
                "kind": "late_alert",
                "title": format!("⚠️ Retard médicament — {pname}"),
                "body": format!("{mname} ({dosage}) prévu à {stime} (+{delay} min). Appelez-le !"),
                "medication_id": med_id,
                "scheduled_date": sdate,
                "scheduled_time": stime,
                "phone": pphone,
                "photo_url": photo_url,
            }))
        };
        let rows: Vec<serde_json::Value> = if auth.is_superadmin() {
            stmt.query_map(params![patient.id], mapper)
                .map(|r| r.flatten().collect())
                .unwrap_or_default()
        } else {
            stmt.query_map(params![patient.id, patient.email], mapper)
                .map(|r| r.flatten().collect())
                .unwrap_or_default()
        };
        out.extend(rows);
    }

    Ok(Json(json!({ "notifications": out })))
}

