use axum::{
    extract::{FromRequestParts, Path, Query, State},
    http::{header, request::Parts, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    db::{generate_invite_code, load_user_by_id, upsert_sso_user, AppState},
    models::{SsoProvider, UpdateProfileInput, User},
};

pub type ApiResult<T> = Result<Json<T>, (StatusCode, Json<serde_json::Value>)>;

pub fn api_error(status: StatusCode, message: impl Into<String>) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(json!({ "error": message.into() })))
}

pub fn db_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Erreur base de données : {e}"))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SessionClaims {
    pub sub: i64,
    pub email: String,
    pub exp: usize,
    pub iat: usize,
}

pub fn create_session_jwt(user_id: i64, email: &str, secret: &str) -> Result<String, String> {
    let now = Utc::now();
    // 30 days so elderly patients on Android APK stay seamlessly signed in!
    let exp = (now + Duration::days(30)).timestamp() as usize;
    let claims = SessionClaims {
        sub: user_id,
        email: email.to_string(),
        exp,
        iat: now.timestamp() as usize,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| e.to_string())
}

pub struct AuthUser {
    pub user: User,
}

impl AuthUser {
    pub fn is_superadmin(&self) -> bool {
        self.user.is_superadmin()
    }
}

pub struct SuperAdmin {
    pub user: User,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let mut token_opt: Option<String> = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(ToOwned::to_owned);

        if token_opt.is_none() {
            if let Some(q) = parts.uri.query() {
                for pair in q.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        if k == "token" && !v.is_empty() {
                            token_opt = urlencoding::decode(v).ok().map(|s| s.into_owned());
                            break;
                        }
                    }
                }
            }
        }

        let token = token_opt.ok_or_else(|| {
            api_error(StatusCode::UNAUTHORIZED, "Authentification SSO requise.")
        })?;

        let decoded = decode::<SessionClaims>(
            &token,
            &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
            &Validation::default(),
        )
        .map_err(|_| api_error(StatusCode::UNAUTHORIZED, "Session expirée ou invalide."))?;

        let conn = state
            .db
            .lock()
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock error"))?;

        let user = load_user_by_id(&conn, decoded.claims.sub)
            .map_err(db_err)?
            .ok_or_else(|| api_error(StatusCode::UNAUTHORIZED, "Utilisateur introuvable."))?;

        Ok(AuthUser { user })
    }
}

impl FromRequestParts<AppState> for SuperAdmin {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth = AuthUser::from_request_parts(parts, state).await?;
        if !auth.is_superadmin() {
            return Err(api_error(
                StatusCode::FORBIDDEN,
                "Accès réservé au Super-Admin.",
            ));
        }
        Ok(SuperAdmin { user: auth.user })
    }
}

pub fn redirect_uri_for_slug(public_base_url: &str, slug: &str) -> String {
    if slug == "oussamma" {
        if let Ok(custom) = std::env::var("OUSSAMMA_SSO_REDIRECT_URI") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    format!(
        "{}/api/auth/sso/{}/callback",
        public_base_url.trim_end_matches('/'),
        slug
    )
}

pub async fn sso_callback_oussamma_handler(
    state: State<AppState>,
    q: Query<SsoCallbackQuery>,
) -> Response {
    sso_callback_handler(state, Path("oussamma".to_string()), q).await
}

fn load_provider_by_slug(conn: &rusqlite::Connection, slug: &str) -> Result<Option<SsoProvider>, String> {
    conn.query_row(
        "SELECT id, slug, name, provider_type, issuer_url, authorize_url, token_url, userinfo_url,
                client_id, client_secret, scopes, is_primary, is_active, created_at
         FROM sso_providers WHERE slug = ?1",
        params![slug],
        |r| {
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
                client_secret: r.get(9)?,
                scopes: r.get(10)?,
                is_primary: r.get::<_, i64>(11)? != 0,
                is_active: r.get::<_, i64>(12)? != 0,
                created_at: r.get(13)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn random_b64(len: usize) -> String {
    let mut bytes = vec![0u8; len];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[derive(Debug, Deserialize)]
struct OidcDiscoveryDoc {
    authorization_endpoint: Option<String>,
    token_endpoint: Option<String>,
    userinfo_endpoint: Option<String>,
}

async fn resolve_oidc_endpoints(
    http: &reqwest::Client,
    provider: &SsoProvider,
) -> Result<(String, String, String), String> {
    if !provider.authorize_url.is_empty() && !provider.token_url.is_empty() {
        return Ok((
            provider.authorize_url.clone(),
            provider.token_url.clone(),
            provider.userinfo_url.clone(),
        ));
    }
    if provider.issuer_url.is_empty() {
        return Err("URLs OIDC ou Issuer URL manquantes.".to_string());
    }
    let disc_url = format!(
        "{}/.well-known/openid-configuration",
        provider.issuer_url.trim_end_matches('/')
    );
    let resp = http
        .get(&disc_url)
        .send()
        .await
        .map_err(|e| format!("Discovery error: {e}"))?;
    let doc: OidcDiscoveryDoc = resp
        .json()
        .await
        .map_err(|e| format!("Discovery JSON error: {e}"))?;
    Ok((
        doc.authorization_endpoint.unwrap_or_default(),
        doc.token_endpoint.unwrap_or_default(),
        doc.userinfo_endpoint.unwrap_or_default(),
    ))
}

#[derive(Debug, Deserialize)]
pub struct SsoStartQuery {
    #[serde(default)]
    pub platform: Option<String>, // "web" | "android"
}

pub async fn sso_start_handler(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<SsoStartQuery>,
) -> Response {
    let prov_opt = state
        .db
        .lock()
        .ok()
        .and_then(|c| load_provider_by_slug(&c, &slug).ok().flatten());
    let Some(prov) = prov_opt else {
        return Redirect::to("/?sso_error=provider_not_found").into_response();
    };
    if !prov.is_active || prov.client_id.trim().is_empty() {
        return Redirect::to("/?sso_error=provider_not_configured").into_response();
    }
    let (auth_url, _, _) = match resolve_oidc_endpoints(&state.http_client, &prov).await {
        Ok(eps) => eps,
        Err(_) => return Redirect::to("/?sso_error=oidc_discovery_failed").into_response(),
    };

    let oidc_state = random_b64(24);
    let code_verifier = random_b64(48);
    let nonce = random_b64(16);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(code_verifier.as_bytes()));
    let platform = match q.platform.as_deref() {
        Some("android") => "android",
        _ => "web",
    };

    if let Ok(conn) = state.db.lock() {
        let _ = conn.execute(
            "INSERT INTO oidc_states (state, provider_slug, code_verifier, nonce, platform, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![oidc_state, slug, code_verifier, nonce, platform, Utc::now().to_rfc3339()],
        );
    }

    let redirect_uri = redirect_uri_for_slug(&state.public_base_url, &slug);
    let url = format!(
        "{auth_url}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
        urlencoding::encode(prov.client_id.trim()),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(&prov.scopes),
        urlencoding::encode(&oidc_state),
        urlencoding::encode(&nonce),
        urlencoding::encode(&challenge),
    );
    Redirect::to(&url).into_response()
}

#[derive(Debug, Deserialize)]
pub struct SsoCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    id_token: Option<String>,
}

fn decode_jwt_payload_unverified(jwt: &str) -> Option<serde_json::Value> {
    let parts: Vec<&str> = jwt.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(parts[1]).ok()?;
    serde_json::from_slice(&decoded).ok()
}

fn extract_roles(val: &serde_json::Value) -> Vec<String> {
    let mut roles = Vec::new();
    if let Some(arr) = val.get("roles").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                roles.push(s.to_string());
            }
        }
    } else if let Some(s) = val.get("role").and_then(|v| v.as_str()) {
        roles.push(s.to_string());
    }
    roles
}

pub async fn sso_callback_handler(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<SsoCallbackQuery>,
) -> Response {
    if let Some(err) = q.error {
        return Redirect::to(&format!("/?sso_error={}", urlencoding::encode(&err))).into_response();
    }
    let (Some(code), Some(st)) = (q.code, q.state) else {
        return Redirect::to("/?sso_error=missing_code_or_state").into_response();
    };

    let state_row: Option<(String, String, String)> = state.db.lock().ok().and_then(|conn| {
        let r = conn
            .query_row(
                "SELECT provider_slug, code_verifier, platform FROM oidc_states WHERE state = ?1",
                params![st],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .ok()
            .flatten();
        let _ = conn.execute("DELETE FROM oidc_states WHERE state = ?1", params![st]);
        r
    });

    let Some((stored_slug, code_verifier, platform)) = state_row else {
        return Redirect::to("/?sso_error=invalid_state").into_response();
    };
    if stored_slug != slug {
        return Redirect::to("/?sso_error=slug_mismatch").into_response();
    }

    let prov_opt = state
        .db
        .lock()
        .ok()
        .and_then(|c| load_provider_by_slug(&c, &slug).ok().flatten());
    let Some(prov) = prov_opt else {
        return Redirect::to("/?sso_error=provider_not_found").into_response();
    };

    let (_, token_url, userinfo_url) = match resolve_oidc_endpoints(&state.http_client, &prov).await {
        Ok(eps) => eps,
        Err(_) => return Redirect::to("/?sso_error=oidc_discovery_failed").into_response(),
    };

    let redirect_uri = redirect_uri_for_slug(&state.public_base_url, &slug);
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", prov.client_id.trim()),
        ("client_secret", prov.client_secret.trim()),
        ("code_verifier", code_verifier.as_str()),
    ];

    let tok_resp = match state.http_client.post(&token_url).form(&form).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => return Redirect::to("/?sso_error=token_exchange_failed").into_response(),
    };
    let tok: TokenResponse = match tok_resp.json().await {
        Ok(t) => t,
        Err(_) => return Redirect::to("/?sso_error=token_parse_failed").into_response(),
    };

    let mut claims = tok
        .id_token
        .as_deref()
        .and_then(decode_jwt_payload_unverified)
        .unwrap_or_else(|| json!({}));

    if !userinfo_url.is_empty() {
        if let Some(at) = tok.access_token.as_deref() {
            if let Ok(ui_resp) = state.http_client.get(&userinfo_url).bearer_auth(at).send().await {
                if ui_resp.status().is_success() {
                    if let Ok(ui_val) = ui_resp.json::<serde_json::Value>().await {
                        if let (Some(base_obj), Some(ui_obj)) = (claims.as_object_mut(), ui_val.as_object()) {
                            for (k, v) in ui_obj {
                                base_obj.insert(k.clone(), v.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    let email = claims
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if email.is_empty() {
        return Redirect::to("/?sso_error=email_missing").into_response();
    }

    let display_name = claims
        .get("name")
        .or_else(|| claims.get("preferred_username"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let avatar_url = claims
        .get("picture")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let external_sub = claims
        .get("sub")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let roles = extract_roles(&claims);

    let user = match state.db.lock() {
        Ok(conn) => match upsert_sso_user(
            &conn,
            &email,
            &display_name,
            &avatar_url,
            &slug,
            &external_sub,
            roles,
            &state.superadmin_email,
        ) {
            Ok(u) => u,
            Err(_) => return Redirect::to("/?sso_error=user_upsert_failed").into_response(),
        },
        Err(_) => return Redirect::to("/?sso_error=db_lock_failed").into_response(),
    };

    let jwt = match create_session_jwt(user.id, &user.email, &state.jwt_secret) {
        Ok(t) => t,
        Err(_) => return Redirect::to("/?sso_error=jwt_sign_failed").into_response(),
    };

    if platform == "android" {
        let deep_link = format!("tn.oussamma.meds://auth#sso_token={}", urlencoding::encode(&jwt));
        let html = format!(
            r#"<!doctype html><html lang="fr"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Connexion réussie — Oussamma Meds</title>
<style>body{{font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;background:#0f172a;color:#f8fafc;padding:24px;text-align:center}}
.card{{max-width:420px;background:#1e293b;padding:32px;border-radius:20px;box-shadow:0 20px 50px rgba(0,0,0,.4)}}
a.btn{{display:inline-block;margin-top:20px;padding:16px 28px;background:#22c55e;color:#052e16;font-weight:700;font-size:18px;border-radius:14px;text-decoration:none}}</style></head>
<body><div class="card"><h2>✅ Connexion réussie</h2><p>Retour automatique vers l'application <strong>Oussamma Meds</strong>…</p>
<a class="btn" href="{deep_link}">Ouvrir Oussamma Meds</a></div>
<script>window.location.href = "{deep_link}";</script></body></html>"#
        );
        return Html(html).into_response();
    }

    Redirect::to(&format!("/#sso_token={}", urlencoding::encode(&jwt))).into_response()
}

#[derive(Debug, Deserialize)]
pub struct DevSandboxInput {
    #[serde(default)]
    pub persona: String, // "superadmin" | "patient" | "caregiver"
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub display_name: String,
}

pub async fn dev_sandbox_handler(
    State(state): State<AppState>,
    Json(input): Json<DevSandboxInput>,
) -> ApiResult<serde_json::Value> {
    if !state.allow_dev_sandbox {
        return Err(api_error(
            StatusCode::FORBIDDEN,
            "Mode Sandbox désactivé en production. Utilisez le SSO oussamma.tn.",
        ));
    }

    let (email, name, roles, phone, senior_mode) = match input.persona.as_str() {
        "patient" => (
            if input.email.is_empty() { "papa@oussamma.tn".to_string() } else { input.email },
            if input.display_name.is_empty() { "Papa (Patient)".to_string() } else { input.display_name },
            vec!["user".to_string()],
            "+216 20 000 001",
            true,
        ),
        "caregiver" => (
            if input.email.is_empty() { "aidant@oussamma.tn".to_string() } else { input.email },
            if input.display_name.is_empty() { "Aidant Famille".to_string() } else { input.display_name },
            vec!["user".to_string()],
            "+216 20 000 002",
            false,
        ),
        _ => (
            if input.email.is_empty() { state.superadmin_email.clone() } else { input.email },
            if input.display_name.is_empty() { "Oussama (Super-Admin)".to_string() } else { input.display_name },
            vec!["super-admin".to_string(), "user".to_string()],
            "+216 20 000 000",
            false,
        ),
    };

    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let user = upsert_sso_user(
        &conn,
        &email,
        &name,
        "",
        "sandbox",
        &format!("sandbox:{email}"),
        roles,
        &state.superadmin_email,
    )
    .map_err(db_err)?;

    let _ = conn.execute(
        "UPDATE users SET phone = CASE WHEN phone = '' THEN ?1 ELSE phone END, senior_mode = ?2 WHERE id = ?3",
        params![phone, if senior_mode { 1 } else { 0 }, user.id],
    );
    let user = load_user_by_id(&conn, user.id).map_err(db_err)?.unwrap_or(user);

    let token = create_session_jwt(user.id, &user.email, &state.jwt_secret)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({ "token": token, "user": user })))
}

pub async fn get_me_handler(auth: AuthUser) -> ApiResult<User> {
    Ok(Json(auth.user))
}

pub async fn update_me_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<UpdateProfileInput>,
) -> ApiResult<User> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let mut u = auth.user;

    if let Some(name) = input.display_name {
        if !name.trim().is_empty() {
            u.display_name = name.trim().to_string();
        }
    }
    if let Some(phone) = input.phone {
        u.phone = phone.trim().to_string();
    }
    if let Some(lang) = input.language {
        if lang == "fr" || lang == "ar" {
            u.language = lang;
        }
    }
    if let Some(tz) = input.timezone {
        if tz.parse::<chrono_tz::Tz>().is_ok() {
            u.timezone = tz;
        }
    }
    if let Some(sm) = input.senior_mode {
        u.senior_mode = sm;
    }
    if let Some(ve) = input.voice_enabled {
        u.voice_enabled = ve;
    }
    if let Some(gm) = input.default_grace_minutes {
        u.default_grace_minutes = gm.clamp(3, 120);
    }
    if input.regenerate_invite_code.unwrap_or(false) {
        u.invite_code = generate_invite_code();
    }

    conn.execute(
        "UPDATE users SET display_name=?1, phone=?2, language=?3, timezone=?4,
            senior_mode=?5, voice_enabled=?6, default_grace_minutes=?7, invite_code=?8
         WHERE id=?9",
        params![
            u.display_name,
            u.phone,
            u.language,
            u.timezone,
            if u.senior_mode { 1 } else { 0 },
            if u.voice_enabled { 1 } else { 0 },
            u.default_grace_minutes,
            u.invite_code,
            u.id
        ],
    )
    .map_err(db_err)?;

    Ok(Json(u))
}

#[derive(Debug, Deserialize)]
pub struct DirectLoginInput {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
struct ParentLoginResp {
    user: Option<ParentUserObj>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ParentUserObj {
    email: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    avatar_url: String,
    #[serde(default)]
    roles: Vec<String>,
}

/// Direct login inside the app (Android APK & Web) using oussamma.tn email + password.
pub async fn direct_login_handler(
    State(state): State<AppState>,
    Json(input): Json<DirectLoginInput>,
) -> ApiResult<serde_json::Value> {
    let email = input.email.trim().to_lowercase();
    if email.is_empty() || input.password.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "E-mail et mot de passe requis."));
    }

    let login_url = format!(
        "{}/api/auth/login",
        state.oussamma_base_url.trim_end_matches('/')
    );
    let resp = state
        .http_client
        .post(&login_url)
        .json(&json!({ "email": email, "password": input.password }))
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| api_error(StatusCode::BAD_GATEWAY, format!("Erreur connexion oussamma.tn: {e}")))?;

    let status = resp.status();
    let parsed: ParentLoginResp = resp
        .json()
        .await
        .map_err(|_| api_error(StatusCode::BAD_GATEWAY, "Réponse invalide de oussamma.tn."))?;

    if !status.is_success() {
        return Err(api_error(
            StatusCode::UNAUTHORIZED,
            parsed.error.unwrap_or_else(|| "Identifiants oussamma.tn incorrects.".to_string()),
        ));
    }

    let Some(pu) = parsed.user else {
        return Err(api_error(StatusCode::UNAUTHORIZED, "Utilisateur oussamma.tn introuvable."));
    };

    let user = {
        let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
        upsert_sso_user(
            &conn,
            &pu.email,
            &pu.display_name,
            &pu.avatar_url,
            "oussamma",
            "",
            pu.roles,
            &state.superadmin_email,
        )
        .map_err(db_err)?
    };

    let token = create_session_jwt(user.id, &user.email, &state.jwt_secret)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({ "token": token, "user": user })))
}

#[derive(Debug, Deserialize)]
pub struct CreateQuickCodeInput {
    pub patient_id: Option<i64>,
    #[serde(default)]
    pub new_patient_name: String,
    #[serde(default)]
    pub new_patient_phone: String,
    #[serde(default)]
    pub new_patient_language: String,
    #[serde(default)]
    pub relation_label: String,
}

fn generate_6digit_code() -> String {
    let mut b = [0u8; 4];
    OsRng.fill_bytes(&mut b);
    let n = u32::from_le_bytes(b) % 900_000 + 100_000;
    format!("{n:06}")
}

/// Generates a 6-digit pairing code (valid 24h) for an elderly patient's Android phone,
/// optionally creating a dedicated patient profile linked to the caller.
pub async fn create_quick_code_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<CreateQuickCodeInput>,
) -> ApiResult<serde_json::Value> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;

    let target_patient_id = if let Some(pid) = input.patient_id {
        let (_, can_edit) = crate::db::patient_access(&conn, &auth.user, pid);
        if !can_edit {
            return Err(api_error(StatusCode::FORBIDDEN, "Accès refusé pour ce patient."));
        }
        pid
    } else if !input.new_patient_name.trim().is_empty() {
        let slug_rand = random_b64(4).to_lowercase();
        let synthetic_email = format!("senior-{slug_rand}@meds.oussamma.tn");
        let lang = if input.new_patient_language == "ar" { "ar" } else { "fr" };
        let created = upsert_sso_user(
            &conn,
            &synthetic_email,
            input.new_patient_name.trim(),
            "",
            "quick-code",
            "",
            vec!["user".to_string()],
            &state.superadmin_email,
        )
        .map_err(db_err)?;
        let _ = conn.execute(
            "UPDATE users SET phone = ?1, language = ?2, senior_mode = 1, voice_enabled = 1 WHERE id = ?3",
            params![input.new_patient_phone.trim(), lang, created.id],
        );
        let rel = if input.relation_label.trim().is_empty() {
            "Papa".to_string()
        } else {
            input.relation_label.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let _ = conn.execute(
            "INSERT INTO care_links (patient_id, caregiver_id, caregiver_email, relation_label, can_edit, alert_enabled, status, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, 1, 'active', ?5)",
            params![created.id, auth.user.id, auth.user.email, rel, now],
        );
        created.id
    } else {
        auth.user.id
    };

    let patient = load_user_by_id(&conn, target_patient_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Patient introuvable."))?;

    let mut code = generate_6digit_code();
    for _ in 0..8 {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM quick_login_codes WHERE code = ?1",
                params![code],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            break;
        }
        code = generate_6digit_code();
    }

    let now = Utc::now();
    let expires_at = (now + Duration::hours(24)).to_rfc3339();
    conn.execute(
        "INSERT INTO quick_login_codes (code, user_id, created_by, expires_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![code, patient.id, auth.user.id, expires_at, now.to_rfc3339()],
    )
    .map_err(db_err)?;

    Ok(Json(json!({
        "code": code,
        "patient_id": patient.id,
        "patient_name": patient.display_name,
        "expires_at": expires_at,
    })))
}

#[derive(Debug, Deserialize)]
pub struct QuickCodeLoginInput {
    pub code: String,
}

pub async fn quick_code_login_handler(
    State(state): State<AppState>,
    Json(input): Json<QuickCodeLoginInput>,
) -> ApiResult<serde_json::Value> {
    let clean: String = input.code.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.len() != 6 {
        return Err(api_error(StatusCode::BAD_REQUEST, "Entrez le code à 6 chiffres."));
    }

    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT user_id, expires_at FROM quick_login_codes WHERE code = ?1",
            params![clean],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db_err)?;

    let Some((user_id, expires_at)) = row else {
        return Err(api_error(StatusCode::UNAUTHORIZED, "Code rapide invalide ou déjà utilisé."));
    };

    let _ = conn.execute("DELETE FROM quick_login_codes WHERE code = ?1", params![clean]);

    if let Ok(exp) = chrono::DateTime::parse_from_rfc3339(&expires_at) {
        if Utc::now() > exp.with_timezone(&Utc) {
            return Err(api_error(StatusCode::UNAUTHORIZED, "Code rapide expiré. Générez-en un nouveau."));
        }
    }

    let user = load_user_by_id(&conn, user_id)
        .map_err(db_err)?
        .ok_or_else(|| api_error(StatusCode::UNAUTHORIZED, "Compte introuvable."))?;

    let token = create_session_jwt(user.id, &user.email, &state.jwt_secret)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({ "token": token, "user": user })))
}

