//! Explicit guest downloads. The webview supplies an episode ID, never a URL or path.
mod save;
mod serve;

use crate::{media_range, source};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
pub(crate) use serve::response;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};
pub(crate) const PREFIX: &str = "hg-inline://offline/";
const IO: &str = "storage";
const FAILED: &str = "failed";
const UNSUPPORTED: &str = "unsupported";
type Result<T> = std::result::Result<T, &'static str>;
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static JOB: Mutex<Option<Item>> = Mutex::new(None);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Item {
    id: String,
    source: String,
    video: i64,
    episode: u32,
    title: String,
    bytes: u64,
    direct: bool,
    percent: u8,
}

fn valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
fn root() -> Result<&'static Path> {
    ROOT.get().map(PathBuf::as_path).ok_or(IO)
}
pub(crate) fn bind(dir: &Path) {
    let path = dir.join("offline-v1");
    if fs::create_dir_all(&path).is_err() {
        return;
    }
    if let Ok(entries) = fs::read_dir(&path) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .strip_suffix(".part")
                .is_some_and(valid)
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    let _ = ROOT.set(path);
}

fn read_items() -> Result<Vec<Item>> {
    let mut items = Vec::new();
    for entry in fs::read_dir(root()?).map_err(|_| IO)? {
        let path = entry.map_err(|_| IO)?.path();
        let Some(id) = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| valid(s))
        else {
            continue;
        };
        let data = fs::read(path.join("item.json")).map_err(|_| IO)?;
        let item: Item = serde_json::from_slice(&data).map_err(|_| IO)?;
        if item.id != id {
            return Err(IO);
        }
        items.push(item);
    }
    items.sort_by(|a, b| a.title.cmp(&b.title).then(a.episode.cmp(&b.episode)));
    Ok(items)
}

#[tauri::command]
pub(crate) async fn offline_list() -> Result<Vec<Item>> {
    tokio::task::spawn_blocking(|| {
        let mut items = read_items()?;
        if let Some(job) = crate::media::lock(&JOB).as_ref() {
            if !items.iter().any(|x| x.id == job.id) {
                items.insert(0, job.clone());
            }
        }
        Ok(items)
    })
    .await
    .map_err(|_| IO)?
}

#[tauri::command]
pub(crate) async fn offline_remove(id: String) -> Result<()> {
    if !valid(&id) {
        return Err(IO);
    }
    tokio::task::spawn_blocking(move || {
        let mut job = crate::media::lock(&JOB);
        if job.as_ref().is_some_and(|x| x.id == id) {
            *job = None;
            return Ok(());
        }
        fs::remove_dir_all(root()?.join(id)).map_err(|_| IO)
    })
    .await
    .map_err(|_| IO)?
}

struct Transfer {
    item: Item,
    temp: PathBuf,
    scope: media_range::PlaylistCacheScope,
    source: Arc<source::store::ActiveSourceSnapshot>,
}
impl Drop for Transfer {
    fn drop(&mut self) {
        let mut job = crate::media::lock(&JOB);
        if job.as_ref().is_some_and(|j| j.id == self.item.id) {
            *job = None;
        }
        drop(job);
        let _ = fs::remove_dir_all(&self.temp);
    }
}
impl Transfer {
    fn check(&self) -> Result<()> {
        if !crate::media::lock(&JOB)
            .as_ref()
            .is_some_and(|j| j.id == self.item.id)
        {
            return Err("cancelled");
        }
        if self.scope != media_range::playlist_cache_scope()
            || !source::store_arc()
                .active_snapshot()
                .is_some_and(|s| Arc::ptr_eq(&self.source, &s))
        {
            return Err("changed");
        }
        Ok(())
    }
    fn progress(&mut self, bytes: usize, percent: u64) -> Result<()> {
        self.check()?;
        self.item.bytes += bytes as u64;
        if self.item.bytes > 4 * 1024 * 1024 * 1024 {
            return Err("limit");
        }
        self.item.percent = percent.min(99) as u8;
        let mut job = crate::media::lock(&JOB);
        let current = job
            .as_mut()
            .filter(|j| j.id == self.item.id)
            .ok_or("cancelled")?;
        *current = self.item.clone();
        Ok(())
    }
    fn commit(&mut self) -> Result<()> {
        self.check()?;
        self.item.percent = 100;
        fs::write(
            self.temp.join("item.json"),
            serde_json::to_vec(&self.item).map_err(|_| IO)?,
        )
        .map_err(|_| IO)?;
        let mut job = crate::media::lock(&JOB);
        if !job.as_ref().is_some_and(|j| j.id == self.item.id) {
            return Err("cancelled");
        }
        fs::rename(&self.temp, root()?.join(&self.item.id)).map_err(|_| IO)?;
        *job = None;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn offline_save(
    source_id: String,
    video: i64,
    episode: u32,
    title: String,
) -> Result<()> {
    let source = source::store_arc()
        .active_snapshot()
        .filter(|s| s.package.manifest.id == source_id)
        .ok_or("changed")?;
    if video <= 0 || episode == 0 {
        return Err(FAILED);
    }
    let mut random = [0u8; 16];
    SystemRandom::new().fill(&mut random).map_err(|_| IO)?;
    let id: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let item = Item {
        id: id.clone(),
        source: source_id,
        video,
        episode,
        title: title.chars().take(180).collect(),
        bytes: 0,
        direct: false,
        percent: 0,
    };
    let mut task = Transfer {
        temp: root()?.join(format!("{id}.part")),
        item,
        source,
        scope: media_range::playlist_cache_scope(),
    };
    {
        let mut job = crate::media::lock(&JOB);
        if job.is_some() {
            return Err("busy");
        }
        *job = Some(task.item.clone());
    }
    if tokio::task::spawn_blocking(read_items)
        .await
        .map_err(|_| IO)??
        .iter()
        .any(|x| x.source == task.item.source && x.video == video && x.episode == episode)
    {
        return Err("exists");
    }
    fs::create_dir(&task.temp).map_err(|_| IO)?;
    task.check()?;
    let mut info = source::invoke_active(
        "playback",
        serde_json::json!({"id":video,"ep":episode}),
        None,
        None,
    )
    .await
    .map_err(|_| FAILED)?;
    task.check()?;
    source::commands::normalize_play_info(&mut info);
    crate::media_referer::register_play_info_media(&mut info);
    let url = info["video_url"]
        .as_str()
        .filter(|u| !u.is_empty())
        .ok_or(FAILED)?;
    task.save(url).await?;
    task.commit()
}
