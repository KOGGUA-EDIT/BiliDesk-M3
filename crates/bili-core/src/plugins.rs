//! Runtime plugin system: user-installable / removable shader plugins.
//!
//! A plugin is a **directory** that contains:
//! - an optional `plugin.json` manifest (when missing or partial, fields are inferred from
//!   the directory name and the `.wgsl` file name), and
//! - exactly one `.wgsl` entry shader (the first one found, sorted by file name, unless the
//!   manifest names it explicitly via `entry`).
//!
//! Nothing here ever panics: unreadable directories, broken JSON and missing entry files are
//! skipped with a `warn!` log. All paths come from [`crate::paths::AppPaths`].
//!
//! Persistence lives in `<data_dir>/plugins/config.json`:
//! ```json
//! { "dirs": ["..."], "disabled": ["plugin_id"], "builtin_ids": ["ai_fsrcnnx"], "seeded": true }
//! ```

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths::{write_atomic, AppPaths};

/// Kind of a plugin. Currently only WGSL shader plugins are supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    Shader,
}

impl Default for PluginKind {
    fn default() -> Self {
        Self::Shader
    }
}

/// Runtime description of one installed plugin.
#[derive(Debug, Clone)]
pub struct PluginManifest {
    /// Directory name or manifest `id`; globally unique.
    pub id: String,
    /// Display name, e.g. "FSRCNNX x2".
    pub name: String,
    /// Short description.
    pub description: String,
    pub kind: PluginKind,
    pub author: String,
    pub version: String,
    pub license: String,
    /// Absolute path of the main `.wgsl` file.
    pub entry: PathBuf,
    /// Directory the plugin lives in.
    pub dir: PathBuf,
    pub enabled: bool,
    pub size_bytes: u64,
    /// Whether this plugin came from the bundled seed set shipped with the app.
    pub builtin: bool,
}

/// A shader plugin bundled into the executable, released to disk on first run.
#[derive(Debug, Clone)]
pub struct BuiltinSeed {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub author: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    /// File name of the entry shader inside the plugin directory.
    pub entry_file: &'static str,
    /// WGSL source embedded at compile time.
    pub wgsl: &'static str,
}

fn seed_registry() -> &'static Mutex<Vec<BuiltinSeed>> {
    static REG: OnceLock<Mutex<Vec<BuiltinSeed>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Vec::new()))
}

/// Register a bundled seed shader. Called by the host app (which owns the shader assets);
/// registering the same `id` twice replaces the previous entry.
pub fn register_builtin_seed(seed: BuiltinSeed) {
    if let Ok(mut reg) = seed_registry().lock() {
        if let Some(slot) = reg.iter_mut().find(|s| s.id == seed.id) {
            *slot = seed;
        } else {
            reg.push(seed);
        }
    }
}

/// All currently registered builtin seeds.
pub fn builtin_seeds() -> Vec<BuiltinSeed> {
    seed_registry().lock().map(|r| r.clone()).unwrap_or_default()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PluginConfig {
    #[serde(default)]
    dirs: Vec<PathBuf>,
    #[serde(default)]
    disabled: Vec<String>,
    #[serde(default)]
    builtin_ids: Vec<String>,
    #[serde(default)]
    seeded: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ManifestFile {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    kind: Option<PluginKind>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    entry: Option<String>,
}

/// Persistent registry of plugin directories plus per-plugin enable state.
pub struct PluginStore {
    config_file: PathBuf,
    default_dir: PathBuf,
    dirs: Vec<PathBuf>,
    disabled: Vec<String>,
    builtin_ids: Vec<String>,
    seeded: bool,
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Reject absolute paths and `..` so a manifest can never point outside its own directory.
fn safe_relative(entry: &str) -> Option<PathBuf> {
    let p = Path::new(entry);
    if p.is_absolute() {
        return None;
    }
    for c in p.components() {
        match c {
            Component::Normal(_) => {}
            _ => return None,
        }
    }
    Some(p.to_path_buf())
}

fn dir_size(path: &Path, depth: u32) -> u64 {
    if depth > 4 {
        return 0;
    }
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for e in rd.flatten() {
        let p = e.path();
        match e.metadata() {
            Ok(m) if m.is_dir() => total += dir_size(&p, depth + 1),
            Ok(m) => total += m.len(),
            Err(_) => {}
        }
    }
    total
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl PluginStore {
    /// Load the persisted store; any failure degrades to a usable default store.
    pub fn load() -> Self {
        let paths = AppPaths::resolve();
        let root = paths.data_dir.join("plugins");
        let config_file = root.join("config.json");
        let default_dir = root.clone();
        let _ = fs::create_dir_all(&default_dir);

        let mut cfg = PluginConfig::default();
        if config_file.exists() {
            match fs::read_to_string(&config_file) {
                Ok(text) => match serde_json::from_str::<PluginConfig>(&text) {
                    Ok(parsed) => cfg = parsed,
                    Err(e) => {
                        tracing::warn!("plugins: config.json 解析失败，使用默认配置: {e}");
                    }
                },
                Err(e) => tracing::warn!("plugins: 读取 config.json 失败，使用默认配置: {e}"),
            }
        }

        let mut dirs: Vec<PathBuf> = Vec::new();
        for d in cfg.dirs {
            if !dirs.iter().any(|x| same_path(x, &d)) {
                dirs.push(d);
            }
        }
        if !dirs.iter().any(|d| same_path(d, &default_dir)) {
            dirs.insert(0, default_dir.clone());
        }

        Self {
            config_file,
            default_dir,
            dirs,
            disabled: cfg.disabled,
            builtin_ids: cfg.builtin_ids,
            seeded: cfg.seeded,
        }
    }

    /// Persist the current state to `<data_dir>/plugins/config.json`.
    pub fn save(&self) -> Result<()> {
        let cfg = PluginConfig {
            dirs: self.dirs.clone(),
            disabled: self.disabled.clone(),
            builtin_ids: self.builtin_ids.clone(),
            seeded: self.seeded,
        };
        let text = serde_json::to_string_pretty(&cfg)?;
        write_atomic(&self.config_file, text.as_bytes())
            .with_context(|| format!("写入 {} 失败", self.config_file.display()))
    }

    /// The default plugin directory (`<data_dir>/plugins`).
    pub fn default_dir(&self) -> &Path {
        &self.default_dir
    }

    /// Path of the persisted config file.
    pub fn config_file(&self) -> &Path {
        &self.config_file
    }

    /// Registered plugin directories (the default directory is always included).
    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// Add an extra directory that will be scanned for plugins.
    pub fn add_dir(&mut self, p: PathBuf) -> Result<()> {
        if !p.is_dir() {
            bail!("不是有效的目录: {}", p.display());
        }
        let p = fs::canonicalize(&p).unwrap_or(p);
        if self.dirs.iter().any(|d| same_path(d, &p)) {
            bail!("该目录已在插件搜索列表中: {}", p.display());
        }
        self.dirs.push(p);
        self.save()
    }

    /// Stop scanning the directory at `idx` (files on disk are NOT deleted).
    pub fn remove_dir(&mut self, idx: usize) -> Result<()> {
        if idx >= self.dirs.len() {
            bail!("插件目录索引越界: {idx}");
        }
        if same_path(&self.dirs[idx], &self.default_dir) {
            bail!("默认插件目录不能移除");
        }
        self.dirs.remove(idx);
        self.save()
    }

    /// Scan every registered directory and return all valid plugins. Never panics.
    pub fn scan(&self) -> Vec<PluginManifest> {
        let mut out = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for dir in &self.dirs {
            let rd = match fs::read_dir(dir) {
                Ok(rd) => rd,
                Err(e) => {
                    tracing::warn!("plugins: 无法读取插件目录 {}: {e}", dir.display());
                    continue;
                }
            };
            let mut children: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            children.sort();

            for child in children {
                match self.read_plugin(&child) {
                    Ok(m) => {
                        if !seen.insert(m.id.clone()) {
                            tracing::warn!("plugins: 插件 id 重复，已跳过: {}", m.id);
                            continue;
                        }
                        out.push(m);
                    }
                    Err(e) => {
                        tracing::warn!("plugins: 跳过无效插件 {}: {e}", child.display());
                    }
                }
            }
        }
        out
    }

    fn read_plugin(&self, dir: &Path) -> Result<PluginManifest> {
        let dir_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("plugin")
            .to_string();

        let mut mf = ManifestFile::default();
        let manifest_path = dir.join("plugin.json");
        if manifest_path.exists() {
            let text = fs::read_to_string(&manifest_path)
                .with_context(|| format!("读取 {} 失败", manifest_path.display()))?;
            mf = serde_json::from_str::<ManifestFile>(&text)
                .with_context(|| format!("{} 解析失败", manifest_path.display()))?;
        }

        // Entry shader: explicit `entry` from the manifest, else the first `*.wgsl` file.
        let entry = match non_empty(mf.entry.clone()) {
            Some(e) => {
                let rel = safe_relative(&e)
                    .with_context(|| format!("entry 路径非法: {e}"))?;
                let p = dir.join(rel);
                if !p.is_file() {
                    bail!("入口着色器不存在: {}", p.display());
                }
                p
            }
            None => {
                let mut wgsl: Vec<PathBuf> = fs::read_dir(dir)
                    .with_context(|| format!("读取 {} 失败", dir.display()))?
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .filter(|p| {
                        p.extension()
                            .and_then(|x| x.to_str())
                            .map(|x| x.eq_ignore_ascii_case("wgsl"))
                            .unwrap_or(false)
                    })
                    .collect();
                wgsl.sort();
                wgsl.into_iter()
                    .next()
                    .with_context(|| "目录中没有 .wgsl 入口文件".to_string())?
            }
        };

        let id = non_empty(mf.id).unwrap_or_else(|| dir_name.clone());
        let name = non_empty(mf.name).unwrap_or_else(|| {
            entry
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| id.clone())
        });

        Ok(PluginManifest {
            enabled: !self.disabled.iter().any(|d| d == &id),
            builtin: self.builtin_ids.iter().any(|b| b == &id),
            id,
            name,
            description: non_empty(mf.description).unwrap_or_default(),
            kind: mf.kind.unwrap_or_default(),
            author: non_empty(mf.author).unwrap_or_else(|| "未知".to_string()),
            version: non_empty(mf.version).unwrap_or_else(|| "0.0.0".to_string()),
            license: non_empty(mf.license).unwrap_or_else(|| "未知".to_string()),
            entry,
            dir: dir.to_path_buf(),
            size_bytes: dir_size(dir, 0),
        })
    }

    /// Look up a single plugin by id.
    pub fn manifest_by_id(&self, id: &str) -> Option<PluginManifest> {
        self.scan().into_iter().find(|m| m.id == id)
    }

    /// Enable / disable a plugin (persisted).
    pub fn set_enabled(&mut self, id: &str, on: bool) -> Result<()> {
        if on {
            self.disabled.retain(|d| d != id);
        } else if !self.disabled.iter().any(|d| d == id) {
            self.disabled.push(id.to_string());
        }
        self.save()
    }

    /// Physically delete the plugin directory from disk.
    pub fn remove_plugin(&mut self, id: &str) -> Result<()> {
        let Some(m) = self.manifest_by_id(id) else {
            bail!("未找到插件: {id}");
        };
        let parent_ok = m
            .dir
            .parent()
            .map(|p| self.dirs.iter().any(|d| same_path(d, p)))
            .unwrap_or(false);
        if !parent_ok {
            bail!("插件目录不在已注册的搜索目录内，拒绝删除: {}", m.dir.display());
        }
        fs::remove_dir_all(&m.dir)
            .with_context(|| format!("删除 {} 失败", m.dir.display()))?;
        self.disabled.retain(|d| d != id);
        self.builtin_ids.retain(|b| b != id);
        self.save()
    }

    /// Whether `id` is currently registered as a bundled builtin plugin.
    pub fn is_builtin(&self, id: &str) -> bool {
        self.builtin_ids.iter().any(|b| b == id)
    }

    /// (Re-)register `id` as a bundled builtin plugin and persist. Used after a user deletes a
    /// builtin plugin and later restores it, so `PluginManifest::builtin` stays correct.
    pub fn mark_builtin(&mut self, id: &str) -> Result<()> {
        if !self.builtin_ids.iter().any(|b| b == id) {
            self.builtin_ids.push(id.to_string());
        }
        self.save()
    }

    /// Restore one bundled builtin plugin: (re)write its seed files into the default plugin
    /// directory, mark it builtin and enable it. Existing files are overwritten so a corrupted
    /// or hand-edited copy is repaired.
    pub fn restore_builtin(&mut self, id: &str) -> Result<()> {
        let Some(seed) = builtin_seeds().into_iter().find(|s| s.id == id) else {
            bail!("没有内置插件种子: {id}");
        };
        fs::create_dir_all(&self.default_dir)
            .with_context(|| format!("创建 {} 失败", self.default_dir.display()))?;
        write_seed(&self.default_dir, &seed)?;
        if !self.builtin_ids.iter().any(|b| b == seed.id) {
            self.builtin_ids.push(seed.id.to_string());
        }
        self.disabled.retain(|d| d != seed.id);
        self.save()
    }

    /// Restore every registered builtin seed that is currently missing or disabled.
    /// Returns the ids that were (re)written.
    pub fn restore_all_builtins(&mut self) -> Result<Vec<String>> {
        let seeds = builtin_seeds();
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        fs::create_dir_all(&self.default_dir)
            .with_context(|| format!("创建 {} 失败", self.default_dir.display()))?;
        let mut restored = Vec::new();
        for seed in seeds {
            let entry = self.default_dir.join(seed.id).join(seed.entry_file);
            let was_disabled = self.disabled.iter().any(|d| d == seed.id);
            if entry.is_file() && !was_disabled && self.is_builtin(seed.id) {
                continue;
            }
            write_seed(&self.default_dir, &seed)?;
            if !self.builtin_ids.iter().any(|b| b == seed.id) {
                self.builtin_ids.push(seed.id.to_string());
            }
            self.disabled.retain(|d| d != seed.id);
            restored.push(seed.id.to_string());
        }
        self.save()?;
        Ok(restored)
    }

    /// On the very first run, release all registered builtin seeds into the default plugin
    /// directory. Subsequent calls are no-ops, so a user-deleted builtin stays deleted.
    pub fn seed_builtin_if_needed(&mut self) -> Result<()> {
        if self.seeded {
            return Ok(());
        }
        let seeds = builtin_seeds();
        fs::create_dir_all(&self.default_dir)
            .with_context(|| format!("创建 {} 失败", self.default_dir.display()))?;

        for seed in seeds {
            let entry = self.default_dir.join(seed.id).join(seed.entry_file);
            if entry.exists() {
                tracing::info!("plugins: 内置插件已存在，跳过释放: {}", seed.id);
            } else {
                write_seed(&self.default_dir, &seed)?;
                tracing::info!(
                    "plugins: 已释放内置插件 {} -> {}",
                    seed.id,
                    self.default_dir.join(seed.id).display()
                );
            }
            if !self.builtin_ids.iter().any(|b| b == seed.id) {
                self.builtin_ids.push(seed.id.to_string());
            }
        }

        self.seeded = true;
        self.save()
    }
}

/// Write one builtin seed (entry shader + `plugin.json`) into `<base>/<id>/`.
fn write_seed(base: &Path, seed: &BuiltinSeed) -> Result<()> {
    let dir = base.join(seed.id);
    fs::create_dir_all(&dir).with_context(|| format!("创建 {} 失败", dir.display()))?;
    let entry = dir.join(seed.entry_file);
    write_atomic(&entry, seed.wgsl.as_bytes())
        .with_context(|| format!("写入 {} 失败", entry.display()))?;
    let mf = ManifestFile {
        id: Some(seed.id.to_string()),
        name: Some(seed.name.to_string()),
        description: Some(seed.description.to_string()),
        kind: Some(PluginKind::Shader),
        author: Some(seed.author.to_string()),
        version: Some(seed.version.to_string()),
        license: Some(seed.license.to_string()),
        entry: Some(seed.entry_file.to_string()),
    };
    let text = serde_json::to_string_pretty(&mf)?;
    let _ = write_atomic(&dir.join("plugin.json"), text.as_bytes());
    Ok(())
}
