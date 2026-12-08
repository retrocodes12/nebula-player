//! The account service's other calls (beyond the synced documents): read with
//! the profile's key or without one, and the few writes the pages make, each
//! refused in a read-only run like every other write.
use super::{load_creds, read_only, CLOUD};
use serde_json::Value;

/// GET `path` of the account service; with the profile's key when `signed` (None when not signed in).
pub fn get(agent: &ureq::Agent, path: &str, signed: bool) -> Option<Value> {
    let url = format!("{CLOUD}{path}");
    let resp = if signed {
        let c = load_creds()?;
        crate::images::with_retry(|| agent.get(&url).header("authorization", &format!("Bearer {}.{}", c.gid, c.token)).call())
    } else {
        crate::images::with_retry(|| agent.get(&url).call())
    };
    let mut resp = resp.ok().filter(|r| r.status().is_success())?;
    serde_json::from_slice(&resp.body_mut().read_to_vec().ok()?).ok()
}

/// A write to the account service (`method` POST, PUT or DELETE): its answer, or the status and the
/// service's own error word when it refused. Nothing is sent in a read-only run.
pub fn send(agent: &ureq::Agent, method: &str, path: &str, body: &Value) -> Result<Value, (u16, String)> {
    if read_only() {
        crate::log(&format!("read-only run: {method} {path} not sent"));
        return Err((0, "read-only".into()));
    }
    let c = load_creds().ok_or((401, "no profile".to_string()))?;
    let (url, auth, text) = (format!("{CLOUD}{path}"), format!("Bearer {}.{}", c.gid, c.token), body.to_string());
    let asked = crate::images::with_retry(|| match method {
        "PUT" => agent.put(&url).config().http_status_as_error(false).build().header("authorization", &auth).header("content-type", "application/json").send(text.as_str()),
        "DELETE" if !body.is_null() => agent.delete(&url).config().http_status_as_error(false).build().header("authorization", &auth).header("content-type", "application/json").force_send_body().send(text.as_str()),
        "DELETE" => agent.delete(&url).config().http_status_as_error(false).build().header("authorization", &auth).call(),
        _ => agent.post(&url).config().http_status_as_error(false).build().header("authorization", &auth).header("content-type", "application/json").send(text.as_str()),
    });
    let mut resp = asked.map_err(|_| (0, String::new()))?;
    let status = resp.status().as_u16();
    let answer: Value = resp.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        Ok(answer)
    } else {
        Err((status, answer["error"].as_str().unwrap_or("").to_string()))
    }
}

/// A POST that needs no profile (signing in with a password, making a profile, recovering one): its answer, or the
/// status and the service's own error word.
pub fn post_open(agent: &ureq::Agent, path: &str, body: &Value) -> Result<Value, (u16, String)> {
    if read_only() {
        return Err((0, "read-only".into()));
    }
    let (url, text) = (format!("{CLOUD}{path}"), body.to_string());
    let asked = crate::images::with_retry(|| agent.post(&url).config().http_status_as_error(false).build().header("content-type", "application/json").send(text.as_str()));
    let mut resp = asked.map_err(|_| (0, String::new()))?;
    let status = resp.status().as_u16();
    let answer: Value = resp.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        Ok(answer)
    } else {
        Err((status, answer["error"].as_str().unwrap_or("").to_string()))
    }
}

/// Takes one synced document off the account (a removed profile's history, list, add-ons…). True when it is gone.
pub fn kv_delete(agent: &ureq::Agent, key: &str) -> bool {
    if read_only() {
        crate::log(&format!("read-only run: {key} not removed"));
        return false;
    }
    if let Some(dir) = super::fake_cloud() {
        let _ = std::fs::remove_file(dir.join(format!("{key}.json")));
        return true;
    }
    match send(agent, "DELETE", &format!("/v1/kv/{key}"), &Value::Null) {
        Ok(_) | Err((404, _)) => true,
        Err(_) => false,
    }
}
