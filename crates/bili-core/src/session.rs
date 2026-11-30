use std::fs;

use bili_api::AuthCookies;

use crate::paths::{write_atomic, AppPaths};

pub struct SessionStore;

impl SessionStore {
    pub fn load(paths: &AppPaths) -> AuthCookies {
        if let Ok(bytes) = fs::read(paths.session_file()) {
            if let Ok(c) = serde_json::from_slice::<AuthCookies>(&bytes) {
                return c;
            }
        }
        AuthCookies::default()
    }

    pub fn save(paths: &AppPaths, cookies: &AuthCookies) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(cookies).unwrap_or_default();
        write_atomic(&paths.session_file(), &bytes)
    }
}
