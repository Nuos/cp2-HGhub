use super::*;
use crate::{media, media_referer};
use std::io::Write;

const CHUNK: u64 = 2 * 1024 * 1024;
const MAX_PARTS: usize = 20000;

fn upstream(line: &str) -> Result<String> {
    let value = line
        .strip_prefix(media::LOCAL_ORIGIN)
        .and_then(|s| s.strip_prefix("/seg?u="))
        .ok_or(UNSUPPORTED)?;
    let url = percent_encoding::percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| UNSUPPORTED)?
        .into_owned();
    if url.starts_with("https://")
        || url.starts_with("http://")
        || media_referer::is_registered_inline_playlist(&url)
        || media_referer::resolve_inline_key(&url).is_some()
    {
        Ok(url)
    } else {
        Err(UNSUPPORTED)
    }
}

// Choose a self-contained rendition. Never save a partial live window or a remote URI.
fn variant(text: &str) -> Result<Option<String>> {
    let mut next = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("#EXT-X-STREAM-INF:") {
            next = !line.contains("AUDIO=") && !line.contains("VIDEO=");
        } else if next && !line.is_empty() && !line.starts_with('#') {
            return upstream(line).map(Some);
        }
    }
    if text.contains("#EXT-X-STREAM-INF:") {
        return Err(UNSUPPORTED);
    }
    Ok(None)
}

struct Part {
    url: String,
    kind: &'static str,
}
fn plan(text: &str) -> Result<(String, Vec<Part>)> {
    if !text.starts_with("#EXTM3U") || !text.lines().any(|s| s.trim() == "#EXT-X-ENDLIST") {
        return Err(UNSUPPORTED);
    }
    let mut parts = Vec::new();
    let mut result = String::new();
    let mut segments = 0;
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if parts.len() >= MAX_PARTS {
            return Err("limit");
        }
        if !line.starts_with('#') {
            parts.push(Part {
                url: upstream(line)?,
                kind: "media",
            });
            result.push_str(&format!("@{}/media", parts.len()));
            segments += 1;
        } else if line.starts_with("#EXT-X-KEY:") || line.starts_with("#EXT-X-MAP:") {
            let (tag, attrs) = media_range::hls_attributes(line).ok_or(UNSUPPORTED)?;
            let key = tag == "#EXT-X-KEY";
            if key && line == "#EXT-X-KEY:METHOD=NONE" {
                result.push_str("#EXT-X-KEY:METHOD=NONE\n");
                continue;
            }
            if key && !attrs.contains(&"METHOD=AES-128") {
                return Err(UNSUPPORTED);
            }
            let kind = if key { "key" } else { "init" };
            let mut local = None;
            let mut iv = None;
            for attr in attrs {
                let (name, value) = attr.trim().split_once('=').ok_or(UNSUPPORTED)?;
                match name {
                    "URI" if local.is_none() => {
                        let path = value
                            .strip_prefix('"')
                            .and_then(|v| v.strip_suffix('"'))
                            .ok_or(UNSUPPORTED)?;
                        parts.push(Part {
                            url: upstream(path)?,
                            kind,
                        });
                        local = Some(format!("@{}/{kind}", parts.len()));
                    }
                    "IV" if key
                        && value.starts_with("0x")
                        && value.len() <= 34
                        && value[2..].bytes().all(|x| x.is_ascii_hexdigit()) =>
                    {
                        iv = Some(value)
                    }
                    "KEYFORMAT" if key && value == "\"identity\"" => (),
                    "METHOD" if key && value == "AES-128" => (),
                    _ => return Err(UNSUPPORTED),
                }
            }
            result.push_str(if key {
                "#EXT-X-KEY:METHOD=AES-128,URI=\""
            } else {
                "#EXT-X-MAP:URI=\""
            });
            result.push_str(&local.ok_or(UNSUPPORTED)?);
            result.push('"');
            if let Some(value) = iv {
                result.push_str(",IV=");
                result.push_str(value);
            }
        } else if line.starts_with("#EXTINF:") {
            let duration = line[8..].split(',').next().ok_or(UNSUPPORTED)?;
            if !duration
                .parse::<f64>()
                .is_ok_and(|v| v.is_finite() && v >= 0.)
            {
                return Err(UNSUPPORTED);
            }
            result.push_str(&format!("#EXTINF:{duration},"));
        } else if matches!(
            line,
            "#EXTM3U" | "#EXT-X-ENDLIST" | "#EXT-X-DISCONTINUITY" | "#EXT-X-INDEPENDENT-SEGMENTS"
        ) {
            result.push_str(line);
        } else if let Some((name, value)) = line.split_once(':') {
            if matches!(
                name,
                "#EXT-X-VERSION"
                    | "#EXT-X-TARGETDURATION"
                    | "#EXT-X-MEDIA-SEQUENCE"
                    | "#EXT-X-DISCONTINUITY-SEQUENCE"
            ) {
                value.parse::<u64>().map_err(|_| UNSUPPORTED)?;
                result.push_str(line);
            } else if line.contains("URI=")
                || matches!(
                    name,
                    "#EXT-X-BYTERANGE" | "#EXT-X-SESSION-KEY" | "#EXT-X-SKIP"
                )
            {
                return Err(UNSUPPORTED);
            } else {
                continue;
            }
        } else {
            continue;
        }
        result.push('\n');
    }
    if segments == 0 || !result.contains("#EXTINF:") {
        return Err(UNSUPPORTED);
    }
    Ok((result, parts))
}

impl Transfer {
    pub(super) async fn save(&mut self, url: &str) -> Result<()> {
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if path.ends_with(".mp4") || path.ends_with(".m4v") {
            self.item.direct = true;
            return self.mp4(url).await;
        }
        let mut address = url.to_owned();
        for _ in 0..4 {
            self.check()?;
            let text = media::load_playlist(&address, media::LOCAL_ORIGIN, true, true)
                .await
                .map_err(|_| FAILED)?;
            if let Some(child) = variant(&text)? {
                address = child;
                continue;
            }
            let (playlist, parts) = plan(&text)?;
            let total = parts.len();
            for (index, part) in parts.into_iter().enumerate() {
                self.check()?;
                let data = if let Some(bytes) = media_referer::resolve_inline_key(&part.url) {
                    bytes
                } else {
                    media::load_segment_raw_with_unwrap(&part.url, self.scope.hls_unwrap)
                        .await
                        .map_err(|_| FAILED)?
                        .1
                };
                if data.is_empty()
                    || data.starts_with(b"#EXTM3U")
                    || (part.kind == "key" && data.len() != 16)
                {
                    return Err(FAILED);
                }
                self.progress(data.len(), ((index + 1) * 100 / total) as u64)?;
                let file = self.temp.join(format!("{}.{}", index + 1, part.kind));
                tokio::task::spawn_blocking(move || fs::write(file, data.as_slice()))
                    .await
                    .map_err(|_| IO)?
                    .map_err(|_| IO)?;
            }
            return fs::write(self.temp.join("index.m3u8"), playlist).map_err(|_| IO);
        }
        Err(UNSUPPORTED)
    }

    async fn mp4(&mut self, url: &str) -> Result<()> {
        let mut file = fs::File::create(self.temp.join("video.mp4")).map_err(|_| IO)?;
        let mut expected = None;
        loop {
            self.check()?;
            let offset = self.item.bytes;
            let range = format!("bytes={offset}-{}", offset + CHUNK - 1);
            let resp =
                media_range::serve_segment(url, Some(&range), media::LOCAL_ORIGIN, false).await;
            let data = resp.body().as_slice();
            if data.is_empty() || (offset == 0 && data.get(4..8) != Some(b"ftyp")) {
                return Err(FAILED);
            }
            let size = match resp.status().as_u16() {
                200 if offset == 0 => data.len() as u64,
                206 => {
                    let (start, len, total) = resp
                        .headers()
                        .get("content-range")
                        .and_then(|h| h.to_str().ok())
                        .and_then(media_range::download_range)
                        .ok_or(FAILED)?;
                    if start != offset
                        || len != data.len() as u64
                        || expected.is_some_and(|n| n != total)
                    {
                        return Err(FAILED);
                    }
                    total
                }
                _ => return Err(FAILED),
            };
            if size > 4 * 1024 * 1024 * 1024 {
                return Err("limit");
            }
            expected = Some(size);
            self.progress(data.len(), (offset + data.len() as u64) * 100 / size)?;
            file.write_all(data).map_err(|_| IO)?;
            if self.item.bytes == size {
                return Ok(());
            }
        }
    }
}
