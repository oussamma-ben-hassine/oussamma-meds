use axum::{extract::State, http::StatusCode, Json};
use serde_json::json;

use crate::{
    auth::{api_error, db_err, ApiResult, SuperAdmin},
    care::load_active_alerts_for_patient,
    db::{load_all_users, AppState},
    meds::{build_daily_schedule, load_patient_medications},
    models::CareLinkView,
    sync::resolve_ecosystem_config,
};

/// Super-Admin global view: sees ALL users/patients, ALL medications, ALL care links, ALL alerts,
/// plus synced theme & SSO AI config status.
pub async fn get_admin_overview_handler(
    State(state): State<AppState>,
    _admin: SuperAdmin,
) -> ApiResult<serde_json::Value> {
    let eco = resolve_ecosystem_config(&state, false).await;

    let (patients_summary, all_care_links, all_active_alerts, total_meds, total_doses_today) = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let users = load_all_users(&conn).map_err(db_err)?;

        let mut patients = Vec::new();
        let mut active_alerts = Vec::new();
        let mut total_meds = 0usize;
        let mut total_doses_today = 0usize;

        for u in &users {
            let meds = load_patient_medications(&conn, u.id).unwrap_or_default();
            let active_meds_count = meds.iter().filter(|m| m.active).count();
            total_meds += active_meds_count;

            let sched = build_daily_schedule(&conn, u, None, true).ok();
            let alerts = load_active_alerts_for_patient(&conn, u.id, true);
            active_alerts.extend(alerts.clone());

            let (today_total, today_taken, today_overdue, adherence_pct, next_time) = match sched {
                Some(s) => {
                    total_doses_today += s.total_count;
                    (
                        s.total_count,
                        s.taken_count,
                        s.overdue_count,
                        s.adherence_pct,
                        s.next_slot.map(|ns| format!("{} · {}", ns.scheduled_time, ns.medication_name)),
                    )
                }
                None => (0, 0, 0, 100, None),
            };

            patients.push(json!({
                "id": u.id,
                "email": u.email,
                "display_name": u.display_name,
                "phone": u.phone,
                "roles": u.roles,
                "language": u.language,
                "timezone": u.timezone,
                "senior_mode": u.senior_mode,
                "invite_code": u.invite_code,
                "active_meds_count": active_meds_count,
                "today_total": today_total,
                "today_taken": today_taken,
                "today_overdue": today_overdue,
                "adherence_pct": adherence_pct,
                "next_dose": next_time,
                "active_alerts_count": alerts.len(),
                "last_login_at": u.last_login_at,
            }));
        }

        let mut cl_stmt = conn
            .prepare(
                "SELECT cl.id, cl.patient_id, p.display_name, p.email, p.phone,
                        cl.caregiver_id, cl.caregiver_email, COALESCE(c.display_name, cl.caregiver_email),
                        COALESCE(c.phone, ''), cl.relation_label, cl.can_edit, cl.alert_enabled,
                        cl.status, cl.created_at
                 FROM care_links cl
                 JOIN users p ON p.id = cl.patient_id
                 LEFT JOIN users c ON c.id = cl.caregiver_id
                 ORDER BY cl.id DESC",
            )
            .map_err(db_err)?;

        let links: Vec<CareLinkView> = cl_stmt
            .query_map([], |r| {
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

        (patients, links, active_alerts, total_meds, total_doses_today)
    };

    Ok(Json(json!({
        "stats": {
            "total_users": patients_summary.len(),
            "total_active_medications": total_meds,
            "total_doses_today": total_doses_today,
            "total_care_links": all_care_links.len(),
            "active_alerts_count": all_active_alerts.len(),
        },
        "users": patients_summary,
        "care_links": all_care_links,
        "active_alerts": all_active_alerts,
        "ecosystem": {
            "connected": eco.connected,
            "source": eco.source,
            "synced_at": eco.synced_at,
            "design": eco.design,
            "ai_enabled": eco.ai_config.enabled,
            "ai_provider": eco.ai_config.provider,
            "ai_model": eco.ai_config.model,
        }
    })))
}
