//! Cihaz resimleri: arka planda yüklenir, pencerede doku olarak çizilir.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use eframe::egui::load::SizedTexture;
use eframe::egui::{
    ColorImage, Context, CornerRadius, Image, Rect, TextureHandle, TextureOptions, Ui, Vec2,
};

use crate::images::{Picture, Source};

pub type Loader = Arc<dyn Fn(&Source) -> Option<Picture> + Send + Sync>;

enum Entry {
    Loading,
    Ready(TextureHandle),
    Missing,
}

#[derive(Default)]
pub struct Pictures {
    entries: HashMap<Source, Entry>,
    requests: Option<Sender<Source>>,
    replies: Option<Receiver<(Source, Option<Picture>)>>,
    next_name: u64,
}

impl Pictures {
    pub fn update(
        &mut self,
        ctx: &Context,
        load: &Loader,
        sources: impl IntoIterator<Item = Source>,
    ) {
        self.receive(ctx);
        let mut fresh = Vec::new();
        for source in sources {
            if !self.entries.contains_key(&source) {
                // shortcut: resim bir kez istenir; başarısız olan uygulama yeniden açılana dek denenmez.
                self.entries.insert(source.clone(), Entry::Loading);
                fresh.push(source);
            }
        }
        if fresh.is_empty() {
            return;
        }
        if self.requests.is_none() {
            let (request_tx, request_rx) = channel();
            let (reply_tx, reply_rx) = channel();
            let ctx = ctx.clone();
            let load = Arc::clone(load);
            thread::spawn(move || {
                while let Ok(source) = request_rx.recv() {
                    let picture = load(&source);
                    if reply_tx.send((source, picture)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
            self.requests = Some(request_tx);
            self.replies = Some(reply_rx);
        }
        let mut failed = Vec::new();
        if let Some(requests) = &self.requests {
            for source in fresh {
                if requests.send(source.clone()).is_err() {
                    failed.push(source);
                }
            }
        }
        for source in failed {
            self.entries.insert(source, Entry::Missing);
        }
    }

    fn receive(&mut self, ctx: &Context) {
        let mut arrived = Vec::new();
        if let Some(replies) = &self.replies {
            while let Ok(reply) = replies.try_recv() {
                arrived.push(reply);
            }
        }
        for (source, picture) in arrived {
            let entry = match picture {
                Some(picture) => {
                    let name = format!("device-picture-{}", self.next_name);
                    self.next_name += 1;
                    let image = ColorImage::from_rgba_unmultiplied(
                        [picture.width, picture.height],
                        &picture.rgba,
                    );
                    Entry::Ready(ctx.load_texture(name, image, TextureOptions::LINEAR))
                }
                None => Entry::Missing,
            };
            self.entries.insert(source, entry);
        }
    }

    pub fn texture(&self, source: &Source) -> Option<TextureHandle> {
        match self.entries.get(source) {
            Some(Entry::Ready(texture)) => Some(texture.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn loading(&self) -> bool {
        self.entries
            .values()
            .any(|entry| matches!(entry, Entry::Loading))
    }
}

/// Resmin en-boy oranını koruyarak `max` kutusuna sığan boyu.
pub fn fit(texture: &TextureHandle, max: Vec2) -> Vec2 {
    let size = texture.resolution_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return Vec2::ZERO;
    }
    let scale = (max.x / size.x).min(max.y / size.y);
    size * scale
}

/// Resmi yuvarlak köşelerle `rect` içine çizer; ekran okuyucuya ayrı düğüm eklemez.
pub fn paint(ui: &Ui, rect: Rect, texture: &TextureHandle, radius: u8) {
    Image::from_texture(SizedTexture::new(texture.id(), texture.resolution_vec2()))
        .corner_radius(CornerRadius::same(radius))
        .paint_at(ui, rect);
}
