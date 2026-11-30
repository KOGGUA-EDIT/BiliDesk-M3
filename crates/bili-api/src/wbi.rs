use md5::{Digest, Md5};
use std::collections::BTreeMap;

pub const MIXIN_KEY_ENC_TAB: [usize; 64] = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
    28, 14, 39, 12, 38, 41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25,
    54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
];

pub const APP_KEY: &str = "1d8b6e7d45233436";
pub const APP_SEC: &str = "560c52ccd288fed045859ed18bffd973";

/// Extract stem from URL like `https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png`
pub fn extract_wbi_key(url: &str) -> String {
    let after_slash = url.rsplit('/').next().unwrap_or(url);
    match after_slash.rfind('.') {
        Some(idx) => after_slash[..idx].to_string(),
        None => after_slash.to_string(),
    }
}

/// Compute 32-char WBI mixin key from img_key + sub_key.
pub fn mixin_key(img_key: &str, sub_key: &str) -> String {
    let raw: Vec<char> = format!("{}{}", img_key, sub_key).chars().collect();
    let mut out = String::with_capacity(32);
    for &idx in MIXIN_KEY_ENC_TAB.iter().take(32) {
        out.push(raw.get(idx).copied().unwrap_or('0'));
    }
    out
}

/// Strip Bilibili forbidden chars `!'()*` and percent-encode for WBI signing.
pub fn encode_wbi_value(v: &str) -> String {
    let filtered: String = v
        .chars()
        .filter(|c| !matches!(c, '!' | '\'' | '(' | ')' | '*'))
        .collect();
    urlencoding::encode(&filtered).into_owned()
}

pub fn md5_hex(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut s = String::with_capacity(32);
    for b in digest {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

/// Sign query parameters with WBI (`wts` + `w_rid`) and return encoded query string.
pub fn sign_wbi_params(params: &[(String, String)], mixin: &str, now_ts: i64) -> String {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in params {
        map.insert(k.clone(), v.clone());
    }
    map.insert("wts".to_string(), now_ts.to_string());

    let query = map
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), encode_wbi_value(v)))
        .collect::<Vec<_>>()
        .join("&");

    let w_rid = md5_hex(&format!("{}{}", query, mixin));
    format!("{}&w_rid={}", query, w_rid)
}

/// Sign App API parameters (`appkey` + `sign`) for Android recommend feed.
pub fn sign_app_params(params: &[(String, String)]) -> String {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in params {
        map.insert(k.clone(), v.clone());
    }
    map.insert("appkey".to_string(), APP_KEY.to_string());

    let query = map
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let sign = md5_hex(&format!("{}{}", query, APP_SEC));
    format!("{}&sign={}", query, sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wbi_mixin_and_sign() {
        let img = extract_wbi_key("https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png");
        let sub = extract_wbi_key("https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png");
        let mk = mixin_key(&img, &sub);
        assert_eq!(mk.len(), 32);
        assert_eq!(mk, "ea1db124af3c7062474693fa704f4ff8");

        let q = sign_wbi_params(
            &[
                ("foo".to_string(), "114".to_string()),
                ("bar".to_string(), "514".to_string()),
                ("baz".to_string(), "1919810".to_string()),
            ],
            &mk,
            1702204169,
        );
        assert!(q.contains("w_rid=8f6f2b5b3d485fe1886cec6a0be8c5d4"));
    }
}
