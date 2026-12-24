mod admin;
mod ai;
mod auth;
mod care;
mod crypto;
mod db;
mod llm;
mod meds;
mod models;
mod scheduler;
mod sync;
mod webpush;

use std::{
    convert::Infallible,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, State},
    http::{header, Method, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{delete, get, post, put},
    Json, Router,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, RwLock};
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tower_http::{
    compression::CompressionLayer,
    cors::{Any, CorsLayer},
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};

use crate::{
    auth::{api_error, ApiResult, AuthUser},
    db::{default_synced_config, init_db, patient_access, AppState},
};

async fn health_handler() -> Json<serde_json::Value> {
    Json(json!({
        "status": "ok",
        "service": "meds.oussamma.tn",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn sse_events_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events_tx.subscribe();
    let user = auth.user;
    let db = state.db.clone();

    let stream = BroadcastStream::new(rx).filter_map(move |msg| {
        let evt = msg.ok()?;
        let allowed = if user.is_superadmin() || evt.patient_id == user.id {
            true
        } else {
            db.lock()
                .ok()
                .map(|c| patient_access(&c, &user, evt.patient_id).0)
                .unwrap_or(false)
        };
        if !allowed {
            return None;
        }
        let data = serde_json::to_string(&evt).ok()?;
        Some(Ok(Event::default().event(evt.event_type).data(data)))
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(20))
            .text("ping"),
    )
}

async fn apk_info_handler(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let apk_path = state.apk_dir.join("oussamma-meds.apk");
    if !apk_path.exists() {
        return Ok(Json(json!({
            "available": false,
            "version": env!("CARGO_PKG_VERSION"),
            "filename": "oussamma-meds.apk",
            "download_url": "/api/download/apk",
        })));
    }
    let meta = std::fs::metadata(&apk_path)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let bytes = std::fs::read(&apk_path)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let sha = Sha256::digest(&bytes);
    let sha_hex: String = sha.iter().map(|b| format!("{b:02x}")).collect();

    Ok(Json(json!({
        "available": true,
        "version": env!("CARGO_PKG_VERSION"),
        "filename": "oussamma-meds.apk",
        "size_bytes": meta.len(),
        "sha256": sha_hex,
        "download_url": "/api/download/apk",
    })))
}

async fn download_apk_handler(State(state): State<AppState>) -> Response {
    let apk_path = state.apk_dir.join("oussamma-meds.apk");
    let Ok(bytes) = tokio::fs::read(&apk_path).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "APK Android pas encore généré sur ce serveur." })),
        )
            .into_response();
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/vnd.android.package-archive")
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"oussamma-meds.apk\"",
        )
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "oussamma_meds=info,tower_http=info".into()),
        )
        .init();

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8098);
    let public_base_url = std::env::var("PUBLIC_BASE_URL")
        .unwrap_or_else(|_| format!("http://localhost:{port}"));
    let oussamma_base_url =
        std::env::var("OUSSAMMA_BASE_URL").unwrap_or_else(|_| "https://oussamma.tn".to_string());
    let jwt_secret = std::env::var("JWT_SECRET")
        .unwrap_or_else(|_| "change-me-meds-oussamma-jwt-secret-key-min-32-chars".to_string());
    let superadmin_email =
        std::env::var("SUPERADMIN_EMAIL").unwrap_or_else(|_| "oussama@oussamma.tn".to_string());
    let db_path =
        std::env::var("DATABASE_PATH").unwrap_or_else(|_| "./data/meds.db".to_string());
    let photos_dir = PathBuf::from(
        std::env::var("PHOTOS_DIR").unwrap_or_else(|_| "./data/photos".to_string()),
    );
    let apk_dir = PathBuf::from(
        std::env::var("APK_DIR").unwrap_or_else(|_| "./apk".to_string()),
    );
    let frontend_dist =
        std::env::var("FRONTEND_DIST").unwrap_or_else(|_| "../frontend/dist".to_string());
    let allow_dev_sandbox = std::env::var("ALLOW_DEV_SANDBOX")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);

    let _ = std::fs::create_dir_all(&photos_dir);
    let conn = init_db(&db_path, &oussamma_base_url).expect("SQLite init failed");
    let _ = webpush::ensure_vapid_keys(&conn);

    let (events_tx, _) = broadcast::channel(256);
    let http_client = reqwest::Client::builder()
        .user_agent("oussamma-meds/1.0")
        .build()
        .expect("reqwest client");

    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        jwt_secret,
        public_base_url,
        oussamma_base_url,
        superadmin_email: superadmin_email.clone(),
        allow_dev_sandbox,
        photos_dir,
        apk_dir,
        http_client,
        cached_sync: Arc::new(RwLock::new((default_synced_config(&superadmin_email), 0))),
        events_tx,
    };

    // Initial background ecosystem sync + 30s overdue medication alert scheduler
    {
        let s = state.clone();
        tokio::spawn(async move {
            let _ = sync::resolve_ecosystem_config(&s, true).await;
        });
    }
    scheduler::spawn_alert_scheduler(state.clone());

    let api = Router::new()
        .route("/health", get(health_handler))
        .route("/bootstrap", get(sync::public_bootstrap_handler))
        // Auth & Profile
        .route("/auth/sso/{slug}/start", get(auth::sso_start_handler))
        .route("/auth/sso/{slug}/callback", get(auth::sso_callback_handler))
        .route("/auth/direct-login", post(auth::direct_login_handler))
        .route("/auth/quick-code", post(auth::create_quick_code_handler))
        .route("/auth/quick-code-login", post(auth::quick_code_login_handler))
        .route("/auth/dev-sandbox", post(auth::dev_sandbox_handler))
        .route("/auth/me", get(auth::get_me_handler).put(auth::update_me_handler))
        // Medications & Photos
        .route(
            "/patients/{patient_id}/medications",
            get(meds::list_medications_handler).post(meds::create_medication_handler),
        )
        .route(
            "/medications/{id}",
            put(meds::update_medication_handler).delete(meds::delete_medication_handler),
        )
        .route("/medications/{id}/photo", post(meds::upload_medication_photo_handler))
        .route("/photos/{filename}", get(meds::serve_photo_handler))
        // Schedule, Alarms, Doses, History
        .route(
            "/patients/{patient_id}/schedule",
            get(meds::get_daily_schedule_handler),
        )
        .route(
            "/patients/{patient_id}/upcoming-alarms",
            get(meds::get_upcoming_alarms_handler),
        )
        .route(
            "/patients/{patient_id}/history",
            get(meds::get_patient_history_handler),
        )
        .route(
            "/patients/{patient_id}/symptoms",
            get(meds::list_symptoms_handler).post(meds::log_symptom_handler),
        )
        .route("/doses/confirm", post(meds::confirm_dose_handler))
        .route("/doses/undo", post(meds::undo_dose_handler))
        // Unified Caregiver / Follow-up & Late Alerts
        .route("/care/overview", get(care::get_care_overview_handler))
        .route("/care/follow-by-code", post(care::follow_by_code_handler))
        .route("/care/invite-caregiver", post(care::invite_caregiver_handler))
        .route("/care/share-link", post(care::share_link_handler))
        .route("/care/share-info/{token}", get(care::get_share_info_handler))
        .route("/care/accept-share-link", post(care::accept_share_link_handler))
        .route(
            "/care/links/{id}",
            put(care::update_care_link_handler).delete(care::delete_care_link_handler),
        )
        .route("/alerts", get(care::list_alerts_handler))
        .route("/alerts/{id}/acknowledge", post(care::acknowledge_alert_handler))
        // Real-time SSE & Web Push
        .route("/events/stream", get(sse_events_handler))
        .route("/push/vapid-public-key", get(webpush::get_vapid_public_key_handler))
        .route("/push/pending-notifications", get(scheduler::pending_notifications_handler))
        .route("/push/subscribe", post(webpush::subscribe_push_handler))
        .route("/push/unsubscribe", delete(webpush::unsubscribe_push_handler))
        .route("/push/test", post(webpush::test_push_handler))
        // APK Download
        .route("/download/apk-info", get(apk_info_handler))
        .route("/download/apk", get(download_apk_handler))
        // AI Tasks (V2 synced from oussamma.tn SSO)
        .route("/ai/scan-prescription", post(ai::scan_prescription_handler))
        .route("/patients/{patient_id}/ai-insights", post(ai::patient_ai_insights_handler))
        .route("/patients/{patient_id}/ai-ask", post(ai::patient_ai_ask_handler))
        // Super-Admin & Ecosystem Sync (SSO + AI Config V2)
        .route("/admin/overview", get(admin::get_admin_overview_handler))
        .route("/admin/sso", get(sync::get_sso_admin_handler).post(sync::upsert_sso_provider_handler))
        .route("/admin/sync-client", put(sync::update_sync_client_handler))
        .route("/admin/ecosystem-sync", post(sync::force_sync_handler))
        .route("/admin/ai/test", post(sync::test_ai_config_handler));

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
        ]);

    let index_html = format!("{}/index.html", frontend_dist.trim_end_matches('/'));
    let static_service = ServeDir::new(&frontend_dist).not_found_service(ServeFile::new(index_html));

    let app = Router::new()
        .route("/callback", get(auth::sso_callback_oussamma_handler))
        .nest("/api", api)
        .fallback_service(static_service)
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .layer(cors)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!("meds.oussamma.tn listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind failed");
    axum::serve(listener, app).await.expect("server error");
}
