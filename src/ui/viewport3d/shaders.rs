//! Compiling a renderer's shaders off the UI thread.
//!
//! A renderer compiles its shaders when it is first given a size, which takes a few tenths of a
//! second (Direct3D 12's compiler is slow) and froze the window where the first frame did it. So
//! another renderer of the same kind is set up on a thread of its own, and the view takes it over
//! once it is ready ([`super::Viewport3d::compile_shaders`]).

use std::sync::mpsc::{self, Receiver, SendError, TryRecvError};

use eframe::egui_wgpu::RenderState;
use moleucle_3dview_rs::MoleculeRenderer;

use super::look::{ActiveRenderer, ViewLook};

/// How far a view's shaders are.
#[derive(Default)]
pub(super) enum Shaders {
    /// Not compiled: the view's renderer would compile them as it draws.
    #[default]
    None,
    /// Being compiled, in the renderer that will arrive.
    Compiling(Receiver<ActiveRenderer>),
    /// The view's renderer has them (or is left to compile them as it draws).
    Ready,
}

impl Shaders {
    /// Start compiling those of `look`'s renderer, asking `ctx` for a frame when done.
    pub fn compile(look: ViewLook, render_state: &RenderState, ctx: &egui::Context) -> Self {
        let (send, receive) = mpsc::channel();
        let (render_state, ctx) = (render_state.clone(), ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("3d-shaders".to_owned())
            .spawn(move || {
                let mut renderer = ActiveRenderer::new(look);
                // The smallest target: the view gives it its own size.
                let made = MoleculeRenderer::ensure_resources(&mut renderer, &render_state, 1, 1);
                if made.is_ok()
                    && let Err(SendError(mut unwanted)) = send.send(renderer)
                {
                    // The view has gone, or no longer waits.
                    unwanted.free_egui_texture(&render_state);
                }
                // Before the frame asked for, which is to find the channel closed after a failure.
                drop(send);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => Shaders::Compiling(receive),
            Err(_) => Shaders::Ready,
        }
    }

    /// The renderer being set up, if it has arrived — or with `wait`, once it has. After a
    /// failure there is none, and the view's own renderer compiles as it draws (and says why it
    /// cannot).
    pub fn arrived(&mut self, wait: bool) -> Option<ActiveRenderer> {
        let Shaders::Compiling(receive) = self else {
            return None;
        };
        let arrived = if wait {
            receive.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            receive.try_recv()
        };
        if !matches!(arrived, Err(TryRecvError::Empty)) {
            *self = Shaders::Ready;
        }
        arrived.ok()
    }
}
