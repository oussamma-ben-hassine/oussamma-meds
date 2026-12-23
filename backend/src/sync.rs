use axum::{extract::State, http::StatusCode, Json};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::json;

use crate::{
    auth::{api_error, db_err, redirect_uri_for_slug, ApiResult, SuperAdmin},
    crypto,
    db::{load_meds_settings, save_meds_settings, AppState},
    llm::call_synced_llm,
    models::{
        AiConfig, DesignConfig, PublicSsoProvider, SsoProvider, SsoProviderInput,
        SyncedEcosystemConfig,
    },
};

#[derive(Debug, Deserialize)]
struct ParentBootstrapPartial {
    #[serde(default)]
    design: DesignConfig,
}

#[derive(Debug, Deserialize)]
struct ParentEcosystemSync {
    synced_at: Option<String>,
    superadmin_email: Option<String>,
    design: Option<DesignConfig>,
    ai_config: Option<AiConfig>,
}

fn load_login_client(state: &AppState) -> (String, String) {
    if let Ok(conn) = state.db.lock() {
        if let Ok(Some(row)) = conn
            .query_row(
                "SELECT client_id, client_secret FROM sso_providers WHERE slug = 'oussamma'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
        {
            return row;
        }
    }
    (String::new(), String::new())
}

/// Uses dedicated super-admin sync client if configured; falls back to login client.
fn load_sync_client(state: &AppState) -> (String, String) {
    let settings = state.db.lock().ok().map(|c| load_meds_settings(&c));
    if let Some(s) = settings {
        if !s.sync_client_id.trim().is_empty() {
            let secret =
                crypto::decrypt(&state.jwt_secret, &s.sync_client_secret_enc).unwrap_or_default();
            if !secret.is_empty() {
                return (s.sync_client_id, secret);
            }
        }
    }
    load_login_client(state)
}

/// Pulls live theme + AI (LLM) config from oussamma.tn (60s cache).
pub async fn resolve_ecosystem_config(
    state: &AppState,
    force_refresh: bool,
) -> SyncedEcosystemConfig {
    let now_ts = Utc::now().timestamp();
    if !force_refresh {
        let guard = state.cached_sync.read().await;
        if guard.1 > 0 && now_ts - guard.1 < 60 {
            return guard.0.clone();
        }
    }

    let base = state.oussamma_base_url.trim_end_matches('/');
    let (cid, csec) = load_sync_client(state);

    // 1. Authenticated ecosystem-sync (Design + AI config)
    if !cid.trim().is_empty() && !csec.trim().is_empty() {
        if let Ok(resp) = state
            .http_client
            .get(format!("{base}/api/admin/ecosystem-sync"))
            .header("X-Oidc-Client-Id", cid.trim())
            .header("X-Oidc-Client-Secret", csec.trim())
            .timeout(std::time::Duration::from_secs(6))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<ParentEcosystemSync>().await {
                    let cfg = SyncedEcosystemConfig {
                        connected: true,
                        source: "oussamma.tn/api/admin/ecosystem-sync (Thème + Config IA)".to_string(),
                        synced_at: parsed.synced_at.or_else(|| Some(Utc::now().to_rfc3339())),
                        superadmin_email: parsed
                            .superadmin_email
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| state.superadmin_email.clone()),
                        design: parsed.design.unwrap_or_default(),
                        ai_config: parsed.ai_config.unwrap_or_default(),
                    };
                    *state.cached_sync.write().await = (cfg.clone(), now_ts);
                    return cfg;
                }
            }
        }
    }

    // 2. Public /api/bootstrap fallback (Theme only)
    if let Ok(resp) = state
        .http_client
        .get(format!("{base}/api/bootstrap"))
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(parsed) = resp.json::<ParentBootstrapPartial>().await {
                let cfg = SyncedEcosystemConfig {
                    connected: true,
                    source: "oussamma.tn/api/bootstrap (Thème synchronisé — configurez le client Sync Super-Admin pour la config IA)".to_string(),
                    synced_at: Some(Utc::now().to_rfc3339()),
                    superadmin_email: state.superadmin_email.clone(),
                    design: parsed.design,
                    ai_config: AiConfig::default(),
                };
                *state.cached_sync.write().await = (cfg.clone(), now_ts);
                return cfg;
            }
        }
    }

    state.cached_sync.read().await.0.clone()
}

pub fn list_public_sso_providers(state: &AppState) -> Vec<PublicSsoProvider> {
    let Ok(conn) = state.db.lock() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT slug, name, provider_type, is_primary, client_id
         FROM sso_providers WHERE is_active = 1 ORDER BY is_primary DESC, id ASC",
    ) else {
        return Vec::new();
    };
    stmt.query_map([], |r| {
        let cid: String = r.get(4)?;
        Ok(PublicSsoProvider {
            slug: r.get(0)?,
            name: r.get(1)?,
            provider_type: r.get(2)?,
            is_primary: r.get::<_, i64>(3)? != 0,
            configured: !cid.trim().is_empty(),
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub async fn public_bootstrap_handler(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let eco = resolve_ecosystem_config(&state, false).await;
    let providers = list_public_sso_providers(&state);
    let apk_path = state.apk_dir.join("oussamma-meds.apk");
    let apk_available = apk_path.exists();
    let apk_size = std::fs::metadata(&apk_path).map(|m| m.len()).unwrap_or(0);

    Ok(Json(json!({
        "service": "meds.oussamma.tn",
        "version": env!("CARGO_PKG_VERSION"),
        "public_base_url": state.public_base_url,
        "oussamma_base_url": state.oussamma_base_url,
        "allow_dev_sandbox": state.allow_dev_sandbox,
        "design": eco.design,
        "ai_ready": eco.ai_config.enabled,
        "ai_provider": if eco.ai_config.enabled { eco.ai_config.provider } else { String::new() },
        "ai_model": if eco.ai_config.enabled { eco.ai_config.model } else { String::new() },
        "sso_providers": providers,
        "apk_available": apk_available,
        "apk_size_bytes": apk_size,
    })))
}

pub async fn get_sso_admin_handler(
    State(state): State<AppState>,
    _admin: SuperAdmin,
) -> ApiResult<serde_json::Value> {
    let eco = resolve_ecosystem_config(&state, false).await;
    let (providers, settings) = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, slug, name, provider_type, issuer_url, authorize_url, token_url, userinfo_url,
                        client_id, client_secret, scopes, is_primary, is_active, created_at
                 FROM sso_providers ORDER BY is_primary DESC, id ASC",
            )
            .map_err(db_err)?;
        let list: Vec<SsoProvider> = stmt
            .query_map([], |r| {
                Ok(SsoProvider {
                    id: r.get(0)?,
                    slug: r.get(1)?,
                    name: r.get(2)?,
                    provider_type: r.get(3)?,
                    issuer_url: r.get(4)?,
                    authorize_url: r.get(5)?,
                    token_url: r.get(6)?,
                    userinfo_url: r.get(7)?,
                    client_id: r.get(8)?,
                    client_secret: if r.get::<_, String>(9)?.is_empty() {
                        String::new()
                    } else {
                        "••••••••".to_string()
                    },
                    scopes: r.get(10)?,
                    is_primary: r.get::<_, i64>(11)? != 0,
                    is_active: r.get::<_, i64>(12)? != 0,
                    created_at: r.get(13)?,
                })
            })
            .map_err(db_err)?
            .flatten()
            .collect();
        let settings = load_meds_settings(&conn);
        (list, settings)
    };

    Ok(Json(json!({
        "providers": providers,
        "redirect_uri_oussamma": redirect_uri_for_slug(&state.public_base_url, "oussamma"),
        "sync_client_id": settings.sync_client_id,
        "sync_client_secret_configured": !settings.sync_client_secret_enc.is_empty(),
        "ecosystem": {
            "connected": eco.connected,
            "source": eco.source,
            "synced_at": eco.synced_at,
            "design": eco.design,
            "ai_enabled": eco.ai_config.enabled,
            "ai_provider": eco.ai_config.provider,
            "ai_model": eco.ai_config.model,
            "ai_endpoint_url": eco.ai_config.endpoint_url,
            "ai_key_configured": !eco.ai_config.api_key.trim().is_empty(),
        }
    })))
}

pub async fn upsert_sso_provider_handler(
    State(state): State<AppState>,
    _admin: SuperAdmin,
    Json(input): Json<SsoProviderInput>,
) -> ApiResult<serde_json::Value> {
    let slug = input.slug.trim().to_lowercase();
    if slug.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Slug SSO requis."));
    }
    {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let existing_secret: Option<String> = conn
            .query_row(
                "SELECT client_secret FROM sso_providers WHERE slug = ?1",
                params![slug],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;

        let secret_to_store = if input.client_secret.trim().is_empty() || input.client_secret.contains('•') {
            existing_secret.unwrap_or_default()
        } else {
            input.client_secret.trim().to_string()
        };

        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO sso_providers
             (slug, name, provider_type, issuer_url, authorize_url, token_url, userinfo_url,
              client_id, client_secret, scopes, is_primary, is_active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(slug) DO UPDATE SET
                name = excluded.name,
                provider_type = excluded.provider_type,
                issuer_url = excluded.issuer_url,
                authorize_url = excluded.authorize_url,
                token_url = excluded.token_url,
                userinfo_url = excluded.userinfo_url,
                client_id = excluded.client_id,
                client_secret = excluded.client_secret,
                scopes = excluded.scopes,
                is_primary = excluded.is_primary,
                is_active = excluded.is_active",
            params![
                slug,
                input.name.trim(),
                input.provider_type.trim(),
                input.issuer_url.trim(),
                input.authorize_url.trim(),
                input.token_url.trim(),
                input.userinfo_url.trim(),
                input.client_id.trim(),
                secret_to_store,
                input.scopes.trim(),
                if input.is_primary { 1 } else { 0 },
                if input.is_active { 1 } else { 0 },
                now
            ],
        )
        .map_err(db_err)?;
    }

    let _ = resolve_ecosystem_config(&state, true).await;
    Ok(Json(json!({ "ok": true, "slug": slug })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateSyncClientInput {
    pub sync_client_id: String,
    #[serde(default)]
    pub sync_client_secret: String,
}

pub async fn update_sync_client_handler(
    State(state): State<AppState>,
    _admin: SuperAdmin,
    Json(input): Json<UpdateSyncClientInput>,
) -> ApiResult<serde_json::Value> {
    {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        let mut settings = load_meds_settings(&conn);
        settings.sync_client_id = input.sync_client_id.trim().to_string();
        if !input.sync_client_secret.trim().is_empty() && !input.sync_client_secret.contains('•') {
            settings.sync_client_secret_enc =
                crypto::encrypt(&state.jwt_secret, input.sync_client_secret.trim());
        }
        save_meds_settings(&conn, &settings).map_err(db_err)?;
    }
    let eco = resolve_ecosystem_config(&state, true).await;
    Ok(Json(json!({
        "ok": true,
        "connected": eco.connected,
        "source": eco.source,
        "ai_enabled": eco.ai_config.enabled,
        "ai_provider": eco.ai_config.provider,
        "ai_model": eco.ai_config.model,
    })))
}

pub async fn force_sync_handler(
    State(state): State<AppState>,
    _admin: SuperAdmin,
) -> ApiResult<serde_json::Value> {
    let eco = resolve_ecosystem_config(&state, true).await;
    Ok(Json(json!({
        "ok": true,
        "connected": eco.connected,
        "source": eco.source,
        "synced_at": eco.synced_at,
        "design": eco.design,
        "ai_enabled": eco.ai_config.enabled,
        "ai_provider": eco.ai_config.provider,
        "ai_model": eco.ai_config.model,
    })))
}

pub async fn test_ai_config_handler(
    State(state): State<AppState>,
    _admin: SuperAdmin,
) -> ApiResult<serde_json::Value> {
    let eco = resolve_ecosystem_config(&state, true).await;
    if !eco.ai_config.enabled {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "La configuration IA n'est pas encore synchronisée ou est désactivée dans oussamma.tn.",
        ));
    }
    let reply = call_synced_llm(
        &state.http_client,
        &eco.ai_config,
        "Tu es l'assistant santé V2 de meds.oussamma.tn. Réponds en 1 phrase courte en français.",
        "Confirme que la connexion IA depuis le SSO oussamma.tn fonctionne pour meds.oussamma.tn.",
    )
    .await
    .map_err(|e| api_error(StatusCode::BAD_GATEWAY, e))?;

    Ok(Json(json!({
        "ok": true,
        "provider": eco.ai_config.provider,
        "model": eco.ai_config.model,
        "reply": reply,
    })))
}
