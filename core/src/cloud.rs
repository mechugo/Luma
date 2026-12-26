//! Cliente da API mobile do app "Positivo Casa Inteligente" (Tuya Cloud).
//!
//! Portado de github.com/gabriellhuver/unofficial-positivo-pcuirn (positivo.js, MIT).
//! CLIENT_ID / SECRET_KEY identificam o APP (estão no APK público), não a sua conta.
//! Usado para: entrar com e-mail/senha e pegar a localKey; plano B pela nuvem.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::Sha256;

const CLIENT_ID: &str = "qk4c93xsttfjsm4ktr94";
const SECRET_KEY: &str = "A_9v5dh8yngmhtxdjen7t7qqx5ggmdf5su_w7vm9gr7meys387fpj7y7yrvx8w554cd";
const ENDPOINT: &str = "https://a1.tuyaus.com/api.json";
const APP_DEVICE_ID: &str = "5fe5abb36728cce7b9cd2185625edccbd6d9bd787e40";

const SIGN_KEYS: [&str; 21] = [
    "a", "v", "lat", "lon", "lang", "deviceId", "imei", "imsi", "appVersion", "ttid", "isH5",
    "h5Token", "os", "clientId", "postData", "time", "requestId", "n4h5", "sid", "sp", "et",
];

#[derive(Debug, Clone)]
pub struct CloudError {
    pub code: String,
    pub message: String,
}

impl CloudError {
    fn new(code: &str, msg: &str) -> Self {
        let text = match code {
            "USER_PASSWD_WRONG" => "Wrong email or password.",
            "USER_NOT_EXISTS" => "This account doesn't exist in Positivo Casa Inteligente.",
            "USER_SESSION_INVALID" | "USER_SESSION_LOSS" => "Session expired. Sign in again.",
            "LOGIN_TOO_MANY_TIMES" => "Too many attempts. Wait a few minutes.",
            "DEVICE_OFFLINE" => "The bulb is offline.",
            "NET" => "No connection to the server.",
            _ => "",
        };
        CloudError {
            code: code.to_string(),
            message: if text.is_empty() { format!("{code}: {msg}") } else { text.to_string() },
        }
    }
    pub fn session_invalid(&self) -> bool {
        self.code == "USER_SESSION_INVALID" || self.code == "USER_SESSION_LOSS"
    }
}

impl std::fmt::Display for CloudError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CloudError {}

pub type Result<T> = std::result::Result<T, CloudError>;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn mobile_hash(data: &str) -> String {
    let h = hex(&Md5::digest(data.as_bytes()));
    format!("{}{}{}{}", &h[8..16], &h[0..8], &h[24..32], &h[16..24])
}

pub fn sign(params: &[(String, String)], post_data: Option<&str>) -> String {
    let mut items: Vec<(String, String)> = params.to_vec();
    if let Some(p) = post_data {
        items.push(("postData".into(), p.to_string()));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    let parts: Vec<String> = items
        .iter()
        .filter(|(k, v)| SIGN_KEYS.contains(&k.as_str()) && !v.is_empty())
        .map(|(k, v)| {
            if k == "postData" {
                format!("{k}={}", mobile_hash(v))
            } else {
                format!("{k}={v}")
            }
        })
        .collect();
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(SECRET_KEY.as_bytes()).unwrap();
    m.update(parts.join("||").as_bytes());
    hex(&m.finalize().into_bytes())
}

fn parse_big(s: &str) -> Option<BigUint> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x") {
        BigUint::parse_bytes(h.as_bytes(), 16)
    } else {
        BigUint::parse_bytes(s.as_bytes(), 10)
    }
}

pub fn enc_password(public_key: &str, exponent: &str, password: &str) -> Option<String> {
    let md5hex = hex(&Md5::digest(password.as_bytes()));
    let n = parse_big(public_key)?;
    let e = parse_big(exponent)?;
    let m = BigUint::from_bytes_be(md5hex.as_bytes());
    let mut c = m.modpow(&e, &n).to_str_radix(16);
    if c.len() % 2 == 1 {
        c.insert(0, '0');
    }
    Some(format!("{}{}", "0".repeat(64), c))
}

fn uuid4() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn as_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudDevice {
    pub name: String,
    pub id: String,
    pub key: Option<String>,
    pub category: String,
    pub online: bool,
}

pub struct Cloud {
    pub sid: Option<String>,
    agent: ureq::Agent,
}

impl Cloud {
    pub fn new(sid: Option<String>) -> Cloud {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(10))
            .user_agent("TY-UA=APP/Android/1.1.6/SDK/null")
            .build();
        Cloud { sid: sid.filter(|s| !s.is_empty()), agent }
    }

    pub fn api(&self, action: &str, post: Option<&Value>, extra: &[(&str, String)], use_sid: bool) -> Result<Value> {
        let post_json = post.map(|p| serde_json::to_string(p).unwrap());
        let version = if action == "tuya.m.device.sub.list" { "1.1" } else { "1.0" };
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut params: Vec<(String, String)> = vec![
            ("appVersion", "1.1.6".to_string()),
            ("appRnVersion", "5.14".into()),
            ("channel", "oem".into()),
            ("deviceId", APP_DEVICE_ID.into()),
            ("platform", "Linux".into()),
            ("requestId", uuid4()),
            ("lang", "en".into()),
            ("a", action.into()),
            ("clientId", CLIENT_ID.into()),
            ("osSystem", "9".into()),
            ("os", "Android".into()),
            ("timeZoneId", "America/Sao_Paulo".into()),
            ("ttid", format!("sdk_tuya@{CLIENT_ID}")),
            ("et", "0.0.1".into()),
            ("v", version.into()),
            ("sdkVersion", "3.10.0".into()),
            ("time", time.to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        for (k, v) in extra {
            params.push((k.to_string(), v.clone()));
        }
        if use_sid {
            if let Some(sid) = &self.sid {
                params.push(("sid".into(), sid.clone()));
            }
        }
        let signature = sign(&params, post_json.as_deref());
        params.push(("sign".into(), signature));

        let mut req = self.agent.post(ENDPOINT);
        for (k, v) in &params {
            req = req.query(k, v);
        }
        let resp = match &post_json {
            Some(p) => req.send_form(&[("postData", p.as_str())]),
            None => req.set("Content-Type", "application/x-www-form-urlencoded").send_string(""),
        };
        let body: Value = match resp {
            Ok(r) => r.into_json().map_err(|e| CloudError::new("NET", &e.to_string()))?,
            Err(ureq::Error::Status(_, r)) => r.into_json().map_err(|e| CloudError::new("NET", &e.to_string()))?,
            Err(e) => return Err(CloudError::new("NET", &e.to_string())),
        };
        if body.get("success").and_then(|v| v.as_bool()) != Some(true) {
            let code = body.get("errorCode").map(as_string).unwrap_or_default();
            let msg = body.get("errorMsg").map(as_string).unwrap_or_default();
            return Err(CloudError::new(if code.is_empty() { "ERROR" } else { &code }, &msg));
        }
        Ok(body.get("result").cloned().unwrap_or(Value::Null))
    }

    pub fn login(&mut self, email: &str, password: &str) -> Result<String> {
        let email = email.trim().to_lowercase();
        let token = self.api(
            "tuya.m.user.email.token.create",
            Some(&json!({"countryCode": 55, "email": email})),
            &[],
            false,
        )?;
        let pk = token.get("publicKey").map(as_string).unwrap_or_default();
        let ex = token.get("exponent").map(as_string).unwrap_or_default();
        let tk = token.get("token").map(as_string).unwrap_or_default();
        let passwd = enc_password(&pk, &ex, password)
            .ok_or_else(|| CloudError::new("ERROR", "invalid public key"))?;
        let info = self.api(
            "tuya.m.user.email.password.login",
            Some(&json!({
                "countryCode": "55",
                "email": email,
                "ifencrypt": 1,
                "options": "{\"group\": 1}",
                "passwd": passwd,
                "token": tk,
            })),
            &[],
            false,
        )?;
        let sid = info.get("sid").map(as_string).unwrap_or_default();
        if sid.is_empty() {
            return Err(CloudError::new("ERROR", "sign-in returned no session"));
        }
        self.sid = Some(sid.clone());
        Ok(sid)
    }

    pub fn list_devices(&self) -> Result<Vec<CloudDevice>> {
        let mut out = Vec::new();
        let groups = self.api("tuya.m.location.list", None, &[], true)?;
        for g in groups.as_array().cloned().unwrap_or_default() {
            let gid = ["groupId", "gid", "id"]
                .iter()
                .find_map(|k| g.get(*k).map(as_string).filter(|s| !s.is_empty()))
                .unwrap_or_default();
            let list = self.api("tuya.m.my.group.device.list", None, &[("gid", gid)], true)?;
            for item in list.as_array().cloned().unwrap_or_default() {
                let dev_id = item.get("devId").map(as_string).unwrap_or_default();
                let info = self
                    .api("tuya.m.device.get", Some(&json!({"devId": dev_id})), &[], true)
                    .unwrap_or_else(|_| item.clone());
                let pick = |k: &str| info.get(k).or_else(|| item.get(k)).map(as_string).unwrap_or_default();
                let key = pick("localKey");
                out.push(CloudDevice {
                    name: Some(pick("name")).filter(|s| !s.is_empty()).unwrap_or_else(|| "Device".into()),
                    id: Some(pick("devId")).filter(|s| !s.is_empty()).unwrap_or(dev_id),
                    key: Some(key).filter(|s| !s.is_empty()),
                    category: Some(pick("category")).filter(|s| !s.is_empty()).unwrap_or_else(|| pick("productType")),
                    online: info.get("isOnline").or_else(|| item.get("isOnline")).and_then(|v| v.as_bool()).unwrap_or(false),
                });
            }
        }
        Ok(out)
    }

    pub fn get_dps(&self, dev_id: &str) -> Result<Map<String, Value>> {
        let mut r = self.api("tuya.m.device.dp.get", Some(&json!({"devId": dev_id})), &[], true)?;
        if let Some(s) = r.as_str() {
            r = serde_json::from_str(s).unwrap_or(Value::Null);
        }
        if let Some(d) = r.get("dps").and_then(|d| d.as_object()) {
            return Ok(d.clone());
        }
        Ok(r.as_object().cloned().unwrap_or_default())
    }

    pub fn set_dps(&self, dev_id: &str, dps: &Map<String, Value>) -> Result<()> {
        let dps_json = serde_json::to_string(dps).unwrap();
        self.api(
            "tuya.m.device.dp.publish",
            Some(&json!({"devId": dev_id, "gwId": dev_id, "dps": dps_json})),
            &[],
            true,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mesmos valores gerados pelo positivo.js original (Node).
    #[test]
    fn signature_matches_js() {
        let params: Vec<(String, String)> = [
            ("appVersion", "1.1.6"), ("a", "tuya.m.device.get"), ("clientId", "qk4c93xsttfjsm4ktr94"),
            ("time", "1700000000"), ("requestId", "abc"), ("sid", "xyz"), ("v", "1.0"), ("os", "Android"),
            ("lang", "en"), ("deviceId", "d"), ("ttid", "t"), ("et", "0.0.1"), ("channel", "oem"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let post = r#"{"devId":"bf00000000000000fake00","ç":"ã"}"#;
        assert_eq!(sign(&params, Some(post)), include_str!("../tests/js_sign.txt").trim());
    }

    #[test]
    fn password_matches_js() {
        let pk = include_str!("../tests/js_pk.txt").trim();
        assert_eq!(
            enc_password(pk, "65537", "minhaSenha123").unwrap(),
            include_str!("../tests/js_pass.txt").trim()
        );
    }
}
