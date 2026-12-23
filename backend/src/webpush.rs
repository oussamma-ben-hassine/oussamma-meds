use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes128Gcm, Nonce,
};
use axum::{extract::State, http::StatusCode, Json};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use hkdf::Hkdf;
use p256::{
    ecdh::diffie_hellman,
    ecdsa::{signature::Signer, Signature, SigningKey},
    elliptic_curve::sec1::ToEncodedPoint,
    PublicKey, SecretKey,
};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;

use crate::{
    auth::{api_error, db_err, ApiResult, AuthUser},
    db::{get_setting, set_setting, AppState},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VapidKeyPair {
    pub private_b64: String, // raw 32-byte scalar base64url
    pub public_b64: String,  // uncompressed 65-byte SEC1 point base64url
}

pub fn ensure_vapid_keys(conn: &Connection) -> Result<VapidKeyPair, String> {
    if let Some(existing) = get_setting::<VapidKeyPair>(conn, "vapid_keys")? {
        if !existing.private_b64.is_empty() && !existing.public_b64.is_empty() {
            return Ok(existing);
        }
    }
    let sk = SecretKey::random(&mut OsRng);
    let pk = sk.public_key();
    let pub_bytes = pk.to_encoded_point(false);
    let pair = VapidKeyPair {
        private_b64: URL_SAFE_NO_PAD.encode(sk.to_bytes()),
        public_b64: URL_SAFE_NO_PAD.encode(pub_bytes.as_bytes()),
    };
    set_setting(conn, "vapid_keys", &pair)?;
    Ok(pair)
}

#[derive(Debug, Clone, Deserialize)]
pub struct PushSubscribeInput {
    pub endpoint: String,
    pub keys: PushKeysInput,
    #[serde(default)]
    pub user_agent: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PushKeysInput {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Debug, Clone)]
pub struct StoredPushSub {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

pub async fn get_vapid_public_key_handler(
    State(state): State<AppState>,
) -> ApiResult<serde_json::Value> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let pair = ensure_vapid_keys(&conn).map_err(db_err)?;
    Ok(Json(json!({ "public_key": pair.public_b64 })))
}

pub async fn subscribe_push_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<PushSubscribeInput>,
) -> ApiResult<serde_json::Value> {
    if input.endpoint.trim().is_empty() || input.keys.p256dh.trim().is_empty() || input.keys.auth.trim().is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "Abonnement Web Push invalide."));
    }
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, user_agent, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(endpoint) DO UPDATE SET
            user_id = excluded.user_id,
            p256dh = excluded.p256dh,
            auth = excluded.auth,
            user_agent = excluded.user_agent",
        params![
            auth.user.id,
            input.endpoint.trim(),
            input.keys.p256dh.trim(),
            input.keys.auth.trim(),
            input.user_agent.trim(),
            now
        ],
    )
    .map_err(db_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct UnsubscribeInput {
    pub endpoint: String,
}

pub async fn unsubscribe_push_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<UnsubscribeInput>,
) -> ApiResult<serde_json::Value> {
    let conn = state.db.lock().map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "DB lock"))?;
    let _ = conn.execute(
        "DELETE FROM push_subscriptions WHERE user_id = ?1 AND endpoint = ?2",
        params![auth.user.id, input.endpoint.trim()],
    );
    Ok(Json(json!({ "ok": true })))
}

pub async fn test_push_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> ApiResult<serde_json::Value> {
    let payload = json!({
        "title": "🔔 Test Oussamma Meds",
        "body": "Les notifications Web Push fonctionnent parfaitement sur cet appareil !",
        "tag": "meds-test",
        "url": "/",
        "urgency": "high"
    });
    let sent = send_push_to_users(&state, &[auth.user.id], &payload).await;
    Ok(Json(json!({ "ok": true, "sent": sent })))
}

fn origin_from_endpoint(endpoint: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(endpoint).map_err(|e| e.to_string())?;
    let scheme = parsed.scheme();
    let host = parsed.host_str().ok_or_else(|| "missing host".to_string())?;
    if let Some(port) = parsed.port() {
        Ok(format!("{scheme}://{host}:{port}"))
    } else {
        Ok(format!("{scheme}://{host}"))
    }
}

fn build_vapid_jwt(keys: &VapidKeyPair, audience: &str, subject: &str) -> Result<String, String> {
    let priv_bytes = URL_SAFE_NO_PAD
        .decode(&keys.private_b64)
        .map_err(|e| e.to_string())?;
    let sk = SecretKey::from_slice(&priv_bytes).map_err(|e| e.to_string())?;
    let signing_key = SigningKey::from(sk);

    let header_b64 = URL_SAFE_NO_PAD.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
    let exp = Utc::now().timestamp() + 12 * 3600;
    let claims = json!({
        "aud": audience,
        "exp": exp,
        "sub": subject,
    });
    let claims_b64 = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
    let signing_input = format!("{header_b64}.{claims_b64}");
    let sig: Signature = signing_key.sign(signing_input.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
    Ok(format!("{signing_input}.{sig_b64}"))
}

/// RFC 8291 + RFC 8188 aes128gcm Web Push payload encryption.
fn encrypt_web_push(
    ua_pub_b64: &str,
    auth_b64: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let ua_pub_bytes = URL_SAFE_NO_PAD
        .decode(ua_pub_b64.trim_end_matches('='))
        .map_err(|e| format!("p256dh decode: {e}"))?;
    let auth_bytes = URL_SAFE_NO_PAD
        .decode(auth_b64.trim_end_matches('='))
        .map_err(|e| format!("auth decode: {e}"))?;

    let ua_pub = PublicKey::from_sec1_bytes(&ua_pub_bytes).map_err(|e| format!("ua pub: {e}"))?;
    let as_secret = SecretKey::random(&mut OsRng);
    let as_pub = as_secret.public_key();
    let as_pub_bytes = as_pub.to_encoded_point(false);

    let shared = diffie_hellman(as_secret.to_nonzero_scalar(), ua_pub.as_affine());

    // Step 1: IKM = HKDF(salt=auth_secret, ikm=ecdh_secret, info="WebPush: info\0" || ua_pub || as_pub, 32)
    let mut ikm_info = Vec::with_capacity(14 + ua_pub_bytes.len() + as_pub_bytes.as_bytes().len());
    ikm_info.extend_from_slice(b"WebPush: info\0");
    ikm_info.extend_from_slice(&ua_pub_bytes);
    ikm_info.extend_from_slice(as_pub_bytes.as_bytes());

    let hk_key = Hkdf::<Sha256>::new(Some(&auth_bytes), shared.raw_secret_bytes().as_slice());
    let mut ikm = [0u8; 32];
    hk_key
        .expand(&ikm_info, &mut ikm)
        .map_err(|e| format!("hkdf ikm: {e}"))?;

    // Step 2: CEK (16) and Nonce (12) derived from random 16-byte salt
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let hk_prk = Hkdf::<Sha256>::new(Some(&salt), &ikm);

    let mut cek = [0u8; 16];
    hk_prk
        .expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|e| format!("hkdf cek: {e}"))?;

    let mut nonce = [0u8; 12];
    hk_prk
        .expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|e| format!("hkdf nonce: {e}"))?;

    // Step 3: Encrypt (plaintext || 0x02 delimiter)
    let mut padded = Vec::with_capacity(plaintext.len() + 1);
    padded.extend_from_slice(plaintext);
    padded.push(0x02);

    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|e| format!("aes key: {e}"))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), padded.as_slice())
        .map_err(|e| format!("aes encrypt: {e}"))?;

    // Step 4: RFC 8188 header: salt(16) || rs(4) || idlen(1=65) || as_pub(65) || ciphertext
    let rs: u32 = 4096;
    let as_bytes = as_pub_bytes.as_bytes();
    let mut body = Vec::with_capacity(16 + 4 + 1 + as_bytes.len() + ciphertext.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&rs.to_be_bytes());
    body.push(as_bytes.len() as u8);
    body.extend_from_slice(as_bytes);
    body.extend_from_slice(&ciphertext);
    Ok(body)
}

pub async fn send_push_to_users(
    state: &AppState,
    user_ids: &[i64],
    payload: &serde_json::Value,
) -> usize {
    if user_ids.is_empty() {
        return 0;
    }
    let (vapid, subs): (VapidKeyPair, Vec<StoredPushSub>) = {
        let Ok(conn) = state.db.lock() else {
            return 0;
        };
        let Ok(keys) = ensure_vapid_keys(&conn) else {
            return 0;
        };
        let mut all = Vec::new();
        for uid in user_ids {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = ?1",
            ) {
                if let Ok(rows) = stmt.query_map(params![uid], |r| {
                    Ok(StoredPushSub {
                        endpoint: r.get(0)?,
                        p256dh: r.get(1)?,
                        auth: r.get(2)?,
                    })
                }) {
                    for s in rows.flatten() {
                        all.push(s);
                    }
                }
            }
        }
        (keys, all)
    };

    let payload_bytes = serde_json::to_vec(payload).unwrap_or_default();
    let subject = format!("mailto:{}", state.superadmin_email);
    let mut sent = 0usize;

    for sub in subs {
        let Ok(aud) = origin_from_endpoint(&sub.endpoint) else {
            continue;
        };
        let Ok(jwt) = build_vapid_jwt(&vapid, &aud, &subject) else {
            continue;
        };
        let Ok(body) = encrypt_web_push(&sub.p256dh, &sub.auth, &payload_bytes) else {
            continue;
        };

        let resp = state
            .http_client
            .post(&sub.endpoint)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", "300")
            .header("Urgency", "high")
            .header("Authorization", format!("vapid t={jwt}, k={}", vapid.public_b64))
            .body(body)
            .timeout(std::time::Duration::from_secs(8))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => {
                sent += 1;
            }
            Ok(r) if r.status().as_u16() == 404 || r.status().as_u16() == 410 => {
                // Subscription expired — prune it
                if let Ok(conn) = state.db.lock() {
                    let _ = conn.execute(
                        "DELETE FROM push_subscriptions WHERE endpoint = ?1",
                        params![sub.endpoint],
                    );
                }
            }
            _ => {}
        }
    }
    sent
}
