//! Pictures from the web for the Feeds applet: list thumbnails, feed icons
//! (`favicon.ico`) and directory artwork, loaded as `<img loading="lazy"
//! referrerpolicy="no-referrer">` loads them: only when a row that shows one
//! is drawn, without a referrer, at most four at a time, decoded by the
//! platform (ImageIO reads ICO too) and scaled down to the size drawn, so a
//! 2,000-pixel photo costs a thumbnail's memory. A failed load is
//! remembered and its fallback (the letter, the glyph) stays.

use gpui_kit::*;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const PARALLEL: usize = 4;
const KEEP: usize = 300;
const MAX_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone)]
enum Entry {
    Waiting,
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

/// The cache; views observe it to draw pictures as they arrive.
pub struct Images {
    entries: HashMap<String, Entry>,
    /// Least recently asked for first.
    order: VecDeque<String>,
    queue: VecDeque<(String, u32)>,
    running: usize,
}

struct Shared(Option<Entity<Images>>);

impl Global for Shared {}

impl Images {
    pub fn get(cx: &mut App) -> Entity<Images> {
        if let Some(Some(images)) = cx.try_global::<Shared>().map(|s| s.0.clone()) {
            return images;
        }
        let images = cx.new(|_| Images { entries: HashMap::new(), order: VecDeque::new(), queue: VecDeque::new(), running: 0 });
        cx.set_global(Shared(Some(images.clone())));
        images
    }

    /// The picture at `url` scaled to fit `size` pixels, if loaded; asks for
    /// it otherwise. `None` while loading and after a failure.
    pub fn image(&mut self, url: &str, size: u32, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let key = format!("{size}|{url}");
        match self.entries.get(&key).cloned() {
            Some(Entry::Ready(image)) => {
                if let Some(at) = self.order.iter().position(|k| *k == key) {
                    let k = self.order.remove(at).unwrap();
                    self.order.push_back(k);
                }
                Some(image)
            }
            Some(_) => None,
            None => {
                self.entries.insert(key.clone(), Entry::Waiting);
                self.order.push_back(key);
                self.queue.push_back((url.to_owned(), size));
                self.pump(cx);
                None
            }
        }
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        while self.running < PARALLEL {
            let Some((url, size)) = self.queue.pop_front() else { break };
            let key = format!("{size}|{url}");
            self.entries.insert(key.clone(), Entry::Loading);
            self.running += 1;
            let task = cx.background_executor().spawn(async move { load(&url, size) });
            cx.spawn(async move |this, cx| {
                let image = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.running -= 1;
                    this.entries.insert(key, image.map_or(Entry::Failed, Entry::Ready));
                    while this.order.len() > KEEP {
                        if let Some(old) = this.order.pop_front() {
                            this.entries.remove(&old);
                        }
                    }
                    this.pump(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

fn load(url: &str, size: u32) -> Option<Arc<RenderImage>> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .user_agent("Notolibra (+feed reader)")
        .build()
        .new_agent();
    let mut response = agent.get(url).call().ok()?;
    let bytes = response.body_mut().with_config().limit(MAX_BYTES).read_to_vec().ok()?;
    let bitmap = crate::editor::platform::decode_image(&bytes)?;
    let (width, height) = (bitmap.width, bitmap.height);
    if width == 0 || height == 0 {
        return None;
    }
    let buffer = image::RgbaImage::from_raw(width, height, bitmap.bgra)?;
    // Cover the box at twice its size (Retina), never larger than the picture.
    let scale = (size as f32 / width.min(height) as f32).min(1.);
    let buffer = if scale < 1. {
        image::imageops::thumbnail(&buffer, ((width as f32 * scale).round() as u32).max(1), ((height as f32 * scale).round() as u32).max(1))
    } else {
        buffer
    };
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}
