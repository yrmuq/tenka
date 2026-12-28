use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, OnceLock, Weak,
        mpsc::{self, SyncSender},
    },
};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};

use crate::jobs;

const WIDTH: u32 = 144;
const HEIGHT: u32 = 108;
const CACHE_LIMIT: usize = 192;

struct Thumbnail {
    texture: TextureHandle,
    dimensions: (u32, u32),
}

type ResultSlot = OnceLock<Option<Thumbnail>>;

struct Entry {
    seen: u64,
    result: Arc<ResultSlot>,
}

struct Request {
    path: Arc<Path>,
    result: Weak<ResultSlot>,
}

#[derive(Default)]
pub(crate) struct Thumbnails {
    entries: HashMap<Arc<Path>, Entry>,
    requests: Option<SyncSender<Request>>,
    pass: u64,
    full: bool,
}

impl Thumbnails {
    pub fn begin_frame(&mut self, context: &Context) {
        // Drop queued work for rows scrolled out of view, but retain finished textures.
        self.entries
            .retain(|_, entry| entry.seen == self.pass || entry.result.get().is_some());
        self.pass = context.cumulative_pass_nr();
        self.full = false;
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn remove(&mut self, path: &Path) {
        self.entries.remove(path);
    }

    pub fn dimensions(&self, path: &Path) -> Option<(u32, u32)> {
        Some(self.entries.get(path)?.result.get()?.as_ref()?.dimensions)
    }

    pub fn get(&mut self, context: &Context, path: &Path) -> Option<TextureId> {
        if let Some(entry) = self.entries.get_mut(path) {
            entry.seen = self.pass;
            return Some(entry.result.get()?.as_ref()?.texture.id());
        }
        if self.full {
            return None;
        }
        if self.entries.len() >= CACHE_LIMIT {
            let (oldest, _) = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.seen != self.pass)
                .min_by_key(|(_, entry)| entry.seen)?;
            self.entries.remove(&Arc::clone(oldest));
        }

        let requests = self.requests.get_or_insert_with(|| worker(context.clone()));
        let path = Arc::<Path>::from(path);
        let result = Arc::new(OnceLock::new());
        let request = Request {
            path: Arc::clone(&path),
            result: Arc::downgrade(&result),
        };
        if requests.try_send(request).is_ok() {
            self.entries.insert(
                path,
                Entry {
                    seen: self.pass,
                    result,
                },
            );
        } else {
            self.full = true;
        }
        None
    }
}

fn worker(context: Context) -> SyncSender<Request> {
    let (send, receive) = mpsc::sync_channel::<Request>(8);
    std::thread::spawn(move || {
        for request in receive {
            if request.result.strong_count() > 0 {
                let thumbnail = load(&context, &request.path);
                if let Some(result) = request.result.upgrade() {
                    let _ = result.set(thumbnail);
                }
            }
            context.request_repaint();
        }
    });
    send
}

fn load(context: &Context, path: &Path) -> Option<Thumbnail> {
    jobs::check_input_size(path).ok()?;
    let bytes = jobs::read_image(path).ok()?;
    let (dimensions, preview) = tenka_core::thumbnail(&bytes, WIDTH, HEIGHT).ok()?;
    let image =
        ColorImage::from_rgba_unmultiplied([WIDTH as usize, HEIGHT as usize], preview.as_raw());
    Some(Thumbnail {
        texture: context.load_texture("queue_thumbnail", image, TextureOptions::LINEAR),
        dimensions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_thumbnails_are_deduplicated_and_cannot_reappear_after_removal() {
        let context = Context::default();
        let (send, receive) = mpsc::sync_channel(1);
        let mut cache = Thumbnails {
            requests: Some(send),
            ..Default::default()
        };
        let path = Path::new("one.jpg");
        cache.begin_frame(&context);
        assert!(cache.get(&context, path).is_none());
        let request = receive.try_recv().unwrap();
        assert!(cache.get(&context, path).is_none());
        assert!(receive.try_recv().is_err());
        cache.remove(path);
        assert!(cache.get(&context, path).is_none());
        assert!(request.result.upgrade().is_none());
        let replacement = receive.try_recv().unwrap();
        cache.clear();
        assert!(replacement.result.upgrade().is_none());
    }

    #[test]
    fn only_a_small_texture_and_original_dimensions_are_kept() {
        let context = Context::default();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.png");
        std::fs::write(&path, crate::APP_ICON).unwrap();
        let thumbnail = load(&context, &path).unwrap();
        assert_eq!(
            thumbnail.texture.resolution(),
            [WIDTH as usize, HEIGHT as usize]
        );
        assert_eq!(
            Some(thumbnail.dimensions),
            tenka_core::Source::probe_dimensions(std::io::Cursor::new(crate::APP_ICON))
        );
        std::fs::write(&path, b"invalid").unwrap();
        assert!(load(&context, &path).is_none());
    }
}
