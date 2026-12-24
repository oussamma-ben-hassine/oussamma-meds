use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::{Duration, Utc};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;

use crate::{
    auth::{api_error, db_err, ApiResult, AuthUser},
    db::{load_user_by_id, patient_access, AppState},
    llm::{call_synced_llm, call_synced_llm_vision, extract_json},
    meds::{build_daily_schedule, load_patient_medications, parse_tz},
    sync::resolve_ecosystem_config,
};

#[derive(Debug, Deserialize)]
pub struct ScanPrescriptionInput {
    pub image_base64: String,
    #[serde(default = "default_mime")]
    pub mime_type: String,
    #[serde(default = "default_lang")]
    pub lang: String,
}

fn default_mime() -> String {
    "image/jpeg".to_string()
}
fn default_lang() -> String {
    "fr".to_string()
}

/// AI Task 1: Scan a prescription or medication box photo and extract structured medications + schedules.
pub async fn scan_prescription_handler(
    State(state): State<AppState>,
    _auth: AuthUser,
    Json(input): Json<ScanPrescriptionInput>,
) -> ApiResult<serde_json::Value> {
    let b64 = input
        .image_base64
        .split(',')
        .next_back()
        .unwrap_or("")
        .trim();
    if b64.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Image requise."));
    }

    let eco = resolve_ecosystem_config(&state, false).await;
    if !eco.ai_config.enabled {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Configuration IA non synchronisée. Renseignez le client Sync Super-Admin dans l’onglet Super-Admin.",
        ));
    }

    let sys = "Tu es un assistant pharmaceutique expert (notamment pour la maladie de Parkinson et les traitements seniors). \
Analyse l'image d'ordonnance ou de boîte de médicament fournie et extrais les médicaments au format JSON strict uniquement (sans texte autour) :
{
  \"medications\": [
    {
      \"name\": \"Nom commercial + dosage (ex: Modopar 125)\",
      \"dosage_label\": \"ex: 1 gélule (100/25 mg)\",
      \"quantity\": 1,
      \"unit\": \"comprimé\" | \"gélule\" | \"gouttes\" | \"cuillère\" | \"sachet\" | \"injection\",
      \"instructions\": \"ex: 30 min avant le repas avec un verre d'eau\",
      \"schedule_times\": [\"08:00\", \"12:00\", \"16:00\", \"20:00\"],
      \"grace_minutes\": 15
    }
  ],
  \"notes\": \"Brève remarque utile (ex: ordonnance lue partiellement ou précaution)\"
}
Si c'est une boîte seule sans horaire visible, propose un horaire standard réaliste (ex: [\"08:00\"]). \
Les heures doivent être au format HH:MM (24h).";

    let user_prompt = if input.lang == "ar" {
        "اقرأ هذه الوصفة الطبية أو علبة الدواء واستخرج الأدوية والأوقات بصيغة JSON المطلوبة (مع تعليمات واضحة)."
    } else {
        "Lis cette ordonnance ou boîte de médicament et extrais tous les médicaments, quantités, consignes et horaires en JSON."
    };

    let raw = call_synced_llm_vision(
        &state.http_client,
        &eco.ai_config,
        sys,
        user_prompt,
        b64,
        &input.mime_type,
    )
    .await
    .map_err(|e| api_error(StatusCode::BAD_GATEWAY, e))?;

    let parsed = extract_json(&raw).unwrap_or_else(|| {
        json!({
            "medications": [],
            "notes": raw
        })
    });

    Ok(Json(json!({
        "ok": true,
        "provider": eco.ai_config.provider,
        "model": eco.ai_config.model,
        "result": parsed,
    })))
}

#[derive(Debug, Deserialize)]
pub struct AiInsightsQuery {
    #[serde(default = "default_lang")]
    pub lang: String,
}

/// AI Task 2: Analyze 14 days of adherence logs for a patient (Parkinson timing insights + neurologist summary).
pub async fn patient_ai_insights_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
    Json(input): Json<AiInsightsQuery>,
) -> ApiResult<serde_json::Value> {
    let eco = resolve_ecosystem_config(&state, false).await;
    if !eco.ai_config.enabled {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Configuration IA non synchronisée. Renseignez le client Sync Super-Admin dans l’onglet Super-Admin.",
        ));
    }

    let (patient_name, meds_json, logs_json) = {
        let conn = state
            .db
            .lock()
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
        if !can_view {
            return Err(api_error(StatusCode::FORBIDDEN, "Accès refusé."));
        }
        let patient = load_user_by_id(&conn, patient_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;
        let meds = load_patient_medications(&conn, patient_id).map_err(db_err)?;

        let tz = parse_tz(&patient.timezone);
        let today = Utc::now().with_timezone(&tz).date_naive();
        let start_date = (today - Duration::days(13)).format("%Y-%m-%d").to_string();

        let mut stmt = conn
            .prepare(
                "SELECT m.name, d.scheduled_date, d.scheduled_time, d.status, d.delay_minutes
                 FROM dose_logs d
                 JOIN medications m ON m.id = d.medication_id
                 WHERE d.patient_id = ?1 AND d.scheduled_date >= ?2
                 ORDER BY d.scheduled_date DESC, d.scheduled_time DESC
                 LIMIT 250",
            )
            .map_err(db_err)?;
        let logs: Vec<serde_json::Value> = stmt
            .query_map(params![patient_id, start_date], |r| {
                Ok(json!({
                    "medication": r.get::<_, String>(0)?,
                    "date": r.get::<_, String>(1)?,
                    "scheduled_time": r.get::<_, String>(2)?,
                    "status": r.get::<_, String>(3)?,
                    "delay_minutes": r.get::<_, Option<i64>>(4)?,
                }))
            })
            .map_err(db_err)?
            .flatten()
            .collect();

        let meds_summary: Vec<serde_json::Value> = meds
            .into_iter()
            .filter(|m| m.active)
            .map(|m| {
                json!({
                    "name": m.name,
                    "dosage": m.dosage_label,
                    "times": m.schedule_times,
                    "instructions": m.instructions,
                })
            })
            .collect();

        (
            patient.display_name,
            serde_json::to_string(&meds_summary).unwrap_or_default(),
            serde_json::to_string(&logs).unwrap_or_default(),
        )
    };

    let sys = if input.lang == "ar" {
        "أنت مساعد طبي ذكي متخصص في متابعة أدوية مرضى باركنسون وكبار السن. قدّم تحليلاً واضحاً ومنظماً بالعربية: 1) ملخص الالتزام، 2) الأوقات التي تشهد تأخيراً متكرراً، 3) نصائح عملية للعائلة، 4) نقاط مهمة لطبيب الأعصاب. لا تستبدل الطبيب."
    } else {
        "Tu es un assistant médical bienveillant spécialisé dans le suivi des traitements Parkinson et seniors. \
Analyse les médicaments et l'historique des 14 derniers jours et rédige un bilan clair en français avec 4 courtes sections :
1) Points positifs de l'observance
2) Créneaux horaires à risque de retard
3) Conseils pratiques pour l'aidant / la famille
4) Points clés à mentionner au neurologue lors de la prochaine visite.
Reste concis et précis (pas de diagnostic médical)."
    };

    let user_prompt = format!(
        "Patient : {patient_name}\nMédicaments actifs : {meds_json}\nHistorique 14 jours : {logs_json}"
    );

    let reply = call_synced_llm(&state.http_client, &eco.ai_config, sys, &user_prompt)
        .await
        .map_err(|e| api_error(StatusCode::BAD_GATEWAY, e))?;

    Ok(Json(json!({
        "ok": true,
        "provider": eco.ai_config.provider,
        "model": eco.ai_config.model,
        "analysis": reply,
    })))
}

#[derive(Debug, Deserialize)]
pub struct AiAskInput {
    pub question: String,
    #[serde(default = "default_lang")]
    pub lang: String,
}

/// AI Task 3: Context-aware Q&A assistant using the patient's live medication list & today's schedule.
pub async fn patient_ai_ask_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(patient_id): Path<i64>,
    Json(input): Json<AiAskInput>,
) -> ApiResult<serde_json::Value> {
    if input.question.trim().is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Question requise."));
    }

    let eco = resolve_ecosystem_config(&state, false).await;
    if !eco.ai_config.enabled {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Configuration IA non synchronisée. Renseignez le client Sync Super-Admin dans l’onglet Super-Admin.",
        ));
    }

    let context = {
        let conn = state
            .db
            .lock()
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let (can_view, _) = patient_access(&conn, &auth.user, patient_id);
        if !can_view {
            return Err(api_error(StatusCode::FORBIDDEN, "Accès refusé."));
        }
        let patient = load_user_by_id(&conn, patient_id)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;
        let sched = build_daily_schedule(&conn, &patient, None, false).map_err(db_err)?;
        let meds = load_patient_medications(&conn, patient_id).map_err(db_err)?;
        json!({
            "patient": patient.display_name,
            "local_time": sched.local_time,
            "medications": meds.into_iter().filter(|m| m.active).map(|m| json!({
                "name": m.name,
                "dosage": m.dosage_label,
                "instructions": m.instructions,
                "times": m.schedule_times,
            })).collect::<Vec<_>>(),
            "today_slots": sched.slots.into_iter().map(|s| json!({
                "time": s.scheduled_time,
                "medication": s.medication_name,
                "status": s.status,
                "taken_at": s.taken_at,
            })).collect::<Vec<_>>(),
        })
    };

    let sys = if input.lang == "ar" {
        "أنت مساعد ذكي لتنظيم أدوية كبار السن ومرضى باركنسون. أجب بوضوح واختصار بالعربية بناءً على جدول أدوية المريض المرفق. ذكّر دائماً باستشارة الطبيب أو الصيدلي في الحالات الطبية."
    } else {
        "Tu es l'assistant médicaments de Oussamma Meds (spécialisé seniors et Parkinson). \
Réponds clairement, chaleureusement et de façon concise en français en t'appuyant sur le planning du patient fourni. \
Rappelle brièvement de confirmer tout ajustement de dose avec le médecin ou pharmacien."
    };

    let user_prompt = format!(
        "Contexte du patient :\n{}\n\nQuestion :\n{}",
        serde_json::to_string_pretty(&context).unwrap_or_default(),
        input.question.trim()
    );

    let reply = call_synced_llm(&state.http_client, &eco.ai_config, sys, &user_prompt)
        .await
        .map_err(|e| api_error(StatusCode::BAD_GATEWAY, e))?;

    Ok(Json(json!({
        "ok": true,
        "provider": eco.ai_config.provider,
        "model": eco.ai_config.model,
        "answer": reply,
    })))
}
