use super::*;
use media_range::{respond_body, CachedRange, MediaBody};
use std::io::{Read, Seek, SeekFrom};
use tauri::http::Response;

fn read(
    dir: &Path,
    path: &str,
    key: &str,
    origin: &str,
    range: Option<&str>,
) -> Option<Response<MediaBody>> {
    let (id, part) = key.split_once('/')?;
    if !valid(id) {
        return None;
    }
    let dir = dir.join(id);
    if path == "/hls" && part == "index.m3u8" {
        let playlist = fs::read_to_string(dir.join(part)).ok()?;
        let prefix = format!("{origin}/seg?u=hg-inline%3A%2F%2Foffline%2F{id}%2F");
        let text = playlist.replace('@', &prefix);
        return Some(respond_body(
            200,
            "application/vnd.apple.mpegurl",
            MediaBody::Owned(text.into_bytes()),
            "no-store",
        ));
    }
    if path != "/seg" {
        return None;
    }
    if part == "video.mp4" {
        let mut f = fs::File::open(dir.join(part)).ok()?;
        let size = usize::try_from(f.metadata().ok()?.len()).ok()?;
        let (start, end) = match media_range::parse_cached_byte_range(range, size) {
            CachedRange::Partial(a, b) => (a, b),
            CachedRange::Full if size > 0 => (0, size - 1),
            _ => {
                return Some(media_range::build_unsatisfiable_body_response(&format!(
                    "bytes */{size}"
                )))
            }
        };
        let end = end.min(start + 2 * 1024 * 1024 - 1);
        let mut bytes = vec![0; end - start + 1];
        f.seek(SeekFrom::Start(start as u64)).ok()?;
        f.read_exact(&mut bytes).ok()?;
        return Some(media_range::build_partial_body_response(
            "video/mp4",
            start as u64,
            end as u64,
            Some(size as u64),
            MediaBody::Owned(bytes),
        ));
    }
    let (num, kind) = part.split_once('/')?;
    let num = num.parse::<u32>().ok()?;
    if !matches!(kind, "media" | "init" | "key") {
        return None;
    }
    let bytes = fs::read(dir.join(format!("{num}.{kind}"))).ok()?;
    let mime = if kind == "key" {
        "application/octet-stream"
    } else if kind == "init"
        || matches!(bytes.get(4..8), Some(b"moof" | b"styp" | b"ftyp" | b"sidx"))
    {
        "video/mp4"
    } else {
        "video/mp2t"
    };
    Some(media_range::serve_cached_body(
        mime,
        Arc::new(bytes),
        range,
        "no-store",
    ))
}

pub(crate) async fn response(
    path: &str,
    key: &str,
    origin: &str,
    range: Option<&str>,
) -> Response<MediaBody> {
    let (path, key, origin, range) = (
        path.to_owned(),
        key.to_owned(),
        origin.to_owned(),
        range.map(str::to_owned),
    );
    tokio::task::spawn_blocking(move || read(root().ok()?, &path, &key, &origin, range.as_deref()))
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            respond_body(
                404,
                "text/plain",
                MediaBody::Static(b"not found"),
                "no-store",
            )
        })
}
