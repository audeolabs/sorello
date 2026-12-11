//! A scene: a name and how to draw it. Every window scene is a `rune::Runtime` over the same state and view the app
//! uses, stepped through frames on a virtual clock and drawn by Rune's renderer into an offscreen target.

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen};
use rune::{Cx, El, Env, Runtime};

/// What a scene writes.
pub enum Output {
    /// A PNG, `width` × `height` physical pixels, RGBA.
    Image {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// A text file (the tray menu's rows).
    Text(String),
}

/// One file of the snapshot set.
pub struct Scene {
    /// The file's name without its extension: lowercase words joined by hyphens, most general first
    /// (`main-general-downloading`, `pill-top-notice-error`).
    pub name: String,
    /// Draws it.
    pub render: Box<dyn Fn(&mut Renderer) -> Output>,
}

/// The GPU and Rune's renderer, made once for every scene.
pub struct Renderer {
    gpu: Gpu,
    renderer: rune::render::Renderer,
}

impl Renderer {
    pub fn new() -> Self {
        let gpu = Gpu::headless();
        let renderer = rune::render::Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        Renderer { gpu, renderer }
    }

    /// Draws `rt` as it stands, `size` DIPs at `scale`.
    pub fn draw<S: 'static>(
        &mut self,
        rt: &mut Runtime<S>,
        size: (f32, f32),
        scale: f32,
    ) -> Output {
        let width = (size.0 * scale).round() as u32;
        let height = (size.1 * scale).round() as u32;
        let target = Offscreen::new(&self.gpu.device, width, height);
        self.renderer
            .render_runtime_to_offscreen(&self.gpu.device, &self.gpu.queue, &target, rt);
        Output::Image {
            width,
            height,
            rgba: target.read(&self.gpu.device),
        }
    }
}

/// A scene of a window: `state` made fresh, drawn by `view` at `size` DIPs and `scale`, dark, after `settle` has
/// stepped it (and 30 frames of 1/60 s, so springs and fades come to rest).
pub fn window<S: 'static>(
    name: impl Into<String>,
    size: (f32, f32),
    scale: f32,
    state: impl Fn() -> S + 'static,
    view: fn(&S, &mut Cx<S>) -> El,
    settle: impl Fn(&mut Runtime<S>) + 'static,
) -> Scene {
    Scene {
        name: name.into(),
        render: Box::new(move |renderer| {
            let mut rt = Runtime::new(state(), view, size, Env::new(true, scale));
            rt.frame(0.0);
            settle(&mut rt);
            for _ in 0..30 {
                rt.frame(1.0 / 60.0);
            }
            renderer.draw(&mut rt, size, scale)
        }),
    }
}
