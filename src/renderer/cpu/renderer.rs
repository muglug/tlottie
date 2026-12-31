//! Public CPU renderer entry points.

use crate::{Composition, Result};
use alloc::vec::Vec;

use super::executor::RenderScratch;

/// Avoid retaining an arbitrarily large second copy of the output bitmap.
const STATIC_BITMAP_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Stateful CPU renderer for a parsed [`Composition`].
///
/// The composition is immutable and shareable while this renderer owns the
/// reusable raster buffers, mask planes, and gradient tables needed between
/// frames. Rendering is synchronous and single-threaded by design.
pub struct CPURenderer {
  pub(super) comp: alloc::sync::Arc<Composition>,
  pub(super) walker: crate::renderer::frame::FrameWalker,
  pub(super) state: RenderScratch,
  pub(super) bitmap: Option<core::ptr::NonNull<[u32]>>,
  pub(super) width: usize,
  pub(super) height: usize,
  pub(super) antialias: bool,
  pub(super) alpha_only: bool,
  pub(super) bitmap_dirty: bool,
  /// Every pixel the last call drew ([`Self::drawn`]).
  pub(super) drawn: super::executor::DirtyBox,
  /// Size of the last call's buffer, if that is clear outside `drawn`.
  pub(super) clear_outside: Option<(usize, usize)>,
  pub(super) solid_repeat: super::backend::SolidRepeat,
  pub(super) surfaces: Vec<super::mapped_surface::Surface>,
  pub(super) surface_dirty: Vec<super::executor::DirtyBox>,
  pub(super) surface_rows: Vec<Vec<super::executor::RowBounds>>,
  pub(super) row_bounds_pool: Vec<Vec<super::executor::RowBounds>>,
  pub(super) mask_accumulator: Option<Vec<u8>>,
  pub(super) alpha_fallback: Vec<u32>,
  /// Final bitmap for a composition proven static by the parser. Repeated
  /// renders are common for players and benchmarks even when frame_count is
  /// one; replaying the complete shape tree in that case only burns CPU.
  static_bitmap: Option<StaticBitmap>,
  model_validated: bool,
}

struct StaticBitmap {
  width: u32,
  height: u32,
  options: crate::RenderOptions,
  pixels: Vec<u32>,
  drawn: super::executor::DirtyBox,
}

impl CPURenderer {
  /// Creates a CPU renderer owning its composition.
  pub fn new(comp: Composition) -> Self {
    Self {
      comp: alloc::sync::Arc::new(comp),
      walker: Default::default(),
      state: RenderScratch::default(),
      bitmap: None,
      width: 0,
      height: 0,
      antialias: true,
      alpha_only: false,
      bitmap_dirty: false,
      drawn: super::executor::DirtyBox::empty(),
      clear_outside: None,
      solid_repeat: Default::default(),
      surfaces: Vec::new(),
      surface_dirty: Vec::new(),
      surface_rows: Vec::new(),
      row_bounds_pool: Vec::new(),
      mask_accumulator: None,
      alpha_fallback: Vec::new(),
      static_bitmap: None,
      model_validated: false,
    }
  }

  /// Creates a CPU renderer over a shared composition.
  pub fn from_shared(comp: alloc::sync::Arc<Composition>) -> Self {
    Self {
      comp,
      walker: Default::default(),
      state: RenderScratch::default(),
      bitmap: None,
      width: 0,
      height: 0,
      antialias: true,
      alpha_only: false,
      bitmap_dirty: false,
      drawn: super::executor::DirtyBox::empty(),
      clear_outside: None,
      solid_repeat: Default::default(),
      surfaces: Vec::new(),
      surface_dirty: Vec::new(),
      surface_rows: Vec::new(),
      row_bounds_pool: Vec::new(),
      mask_accumulator: None,
      alpha_fallback: Vec::new(),
      static_bitmap: None,
      model_validated: false,
    }
  }

  /// Returns the underlying composition.
  pub fn composition(&self) -> &Composition {
    &self.comp
  }

  /// The box of the pixels that the last call drew on, for a host that
  /// converts or uploads no more than that. Outside it that call left the
  /// buffer clear, or as it was without [`crate::RenderOptions::clear`].
  ///
  /// It can be larger than what shows, never smaller. Empty when nothing was
  /// drawn, before the first call and after one that failed. A copy kept from
  /// frame to frame changes in this box and in the one of the frame before.
  pub fn drawn(&self) -> crate::PixelRect {
    self.drawn.rect()
  }

  /// Gets `target` ready for a frame, and forgets what the last call drew.
  pub(super) fn clear<T: Copy + Default>(&mut self, target: &mut [T], width: usize, height: usize, options: crate::RenderOptions) {
    if options.clear {
      if options.same_buffer && self.clear_outside == Some((width, height)) {
        if let Some(rows) = target.get_mut(self.drawn.rows(width)) {
          rows.fill(T::default());
        }
      } else {
        target.fill(T::default());
      }
    }
    self.drawn = super::executor::DirtyBox::empty();
    self.clear_outside = options.clear.then_some((width, height));
  }

  fn forget_drawn(&mut self) {
    self.drawn = super::executor::DirtyBox::empty();
    self.clear_outside = None;
  }

  /// Renders a frame with explicit [`crate::RenderOptions`].
  ///
  /// Resource limits can interrupt a frame with [`crate::Error::LimitExceeded`].
  /// Discard the partially rendered output on error; the renderer remains usable.
  pub fn render(&mut self, frame: f32, pixels: &mut [u32], width: u32, height: u32, options: crate::RenderOptions) -> Result<()> {
    #[cfg(test)]
    let before = (!options.clear).then(|| pixels.to_vec());
    let result = self.render_frame(frame, pixels, width, height, options);
    if result.is_err() {
      self.forget_drawn();
    }
    #[cfg(test)]
    if result.is_ok() {
      assert_drawn_holds_changes(self.drawn(), pixels, before.as_deref(), width, height);
    }
    result
  }

  pub(super) fn render_frame(&mut self, frame: f32, pixels: &mut [u32], width: u32, height: u32, options: crate::RenderOptions) -> Result<()> {
    crate::renderer::frame::budget::canvas_size(width, height)?;
    if !self.model_validated {
      crate::renderer::frame::budget::validate_model(&self.comp)?;
      self.model_validated = true;
    }
    if options.clear && self.comp.is_static() {
      if let Some(cached) = self.static_bitmap.take() {
        // How the buffer is cleared doesn't change the picture.
        let picture = crate::RenderOptions { same_buffer: false, ..options };
        if cached.width == width && cached.height == height && cached.options == picture {
          let Some(target) = pixels.get_mut(..cached.pixels.len()) else {
            return Err(crate::Error::InvalidLottie {
              offset: 0,
              what: "pixel buffer too small",
            });
          };
          let size = (width as usize, height as usize);
          if options.same_buffer && self.clear_outside == Some(size) {
            self.clear(target, size.0, size.1, options);
            let rows = cached.drawn.rows(size.0);
            if let (Some(rows), Some(source)) = (target.get_mut(rows.clone()), cached.pixels.get(rows)) {
              rows.copy_from_slice(source);
            }
          } else {
            target.copy_from_slice(&cached.pixels);
            self.clear_outside = Some(size);
          }
          self.drawn = cached.drawn;
          self.static_bitmap = Some(cached);
          return Ok(());
        }
      }
    }
    let composition = alloc::sync::Arc::clone(&self.comp);
    let mut walker = core::mem::take(&mut self.walker);
    let result = self.with_bitmap(pixels, width, height, options, |renderer| {
      walker.render_validated(&composition, frame, width, height, options, renderer)
    });
    self.walker = walker;
    if result.is_err() {
      self.walker = Default::default();
      self.state = Default::default();
      self.static_bitmap = None;
      self.row_bounds_pool.clear();
    }
    if result.is_ok() && options.clear && self.comp.is_static() {
      let pixel_count = (width as usize).saturating_mul(height as usize);
      let cache_fits = pixel_count.checked_mul(core::mem::size_of::<u32>()).is_some_and(|bytes| bytes <= STATIC_BITMAP_CACHE_BYTES);
      if cache_fits {
        let Some(rendered) = pixels.get(..pixel_count) else {
          return result;
        };
        self.static_bitmap = Some(StaticBitmap {
          width,
          height,
          options: crate::RenderOptions { same_buffer: false, ..options },
          drawn: self.drawn,
          pixels: {
            let mut cached = Vec::new();
            if cached.try_reserve_exact(pixel_count).is_err() {
              // Caching is optional; the frame has already rendered.
              self.static_bitmap = None;
              return result;
            }
            cached.extend_from_slice(rendered);
            cached
          },
        });
      } else {
        self.static_bitmap = None;
      }
    }
    result
  }

  /// Renders a frame directly into a one-byte-per-pixel alpha mask.
  /// Discard the output on error, as with [`Self::render`].
  pub fn render_alpha8(&mut self, frame: f32, alpha: &mut [u8], width: u32, height: u32, options: crate::RenderOptions) -> Result<()> {
    #[cfg(test)]
    let before = (!options.clear).then(|| alpha.to_vec());
    let result = self.render_alpha8_frame(frame, alpha, width, height, options);
    if result.is_err() {
      self.forget_drawn();
    }
    #[cfg(test)]
    if result.is_ok() {
      assert_drawn_holds_changes(self.drawn(), alpha, before.as_deref(), width, height);
    }
    result
  }

  fn render_alpha8_frame(&mut self, frame: f32, alpha: &mut [u8], width: u32, height: u32, mut options: crate::RenderOptions) -> Result<()> {
    crate::renderer::frame::budget::canvas_size(width, height)?;
    if !self.model_validated {
      crate::renderer::frame::budget::validate_model(&self.comp)?;
      self.model_validated = true;
    }
    let limits = crate::Limits::default();
    if width == 0 || height == 0 || width > limits.max_dimension || height > limits.max_dimension {
      return Err(crate::Error::InvalidLottie {
        offset: 0,
        what: "render size out of range",
      });
    }
    let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
      return Err(crate::Error::InvalidLottie {
        offset: 0,
        what: "render size overflow",
      });
    };
    let Some(target) = alpha.get_mut(..pixel_count) else {
      return Err(crate::Error::InvalidLottie {
        offset: 0,
        what: "alpha buffer too small",
      });
    };
    // Luma mattes depend on source RGB, so they are the one case that cannot
    // be evaluated by an alpha-only backend. Keep a reusable RGBA fallback
    // for those uncommon compositions; ordinary Alpha8 rendering never
    // allocates or converts a color bitmap.
    if composition_uses_luma_matte(&self.comp) {
      let mut color = core::mem::take(&mut self.alpha_fallback);
      if color.try_reserve(pixel_count.saturating_sub(color.len())).is_err() {
        return Err(crate::Error::LimitExceeded(crate::Limit::RenderMemory));
      }
      color.resize(pixel_count, 0);
      if !options.clear {
        for (pixel, &alpha) in color.iter_mut().zip(target.iter()) {
          *pixel = u32::from(alpha) << 24;
        }
      }
      options.alpha_only = false;
      // This isn't the caller's buffer.
      options.same_buffer = false;
      let result = self.render(frame, &mut color, width, height, options);
      if result.is_ok() {
        for (out, &pixel) in target.iter_mut().zip(&color) {
          *out = (pixel >> 24) as u8;
        }
      }
      self.alpha_fallback = color;
      return result;
    }
    options.alpha_only = true;
    self.state.cov_cache.set_budget_for_canvas(width as usize, height as usize);
    self.state.cov_cache.frame_tick();
    let composition = alloc::sync::Arc::clone(&self.comp);
    let mut walker = core::mem::take(&mut self.walker);
    self.clear(target, width as usize, height as usize, options);
    let mut backend = super::alpha_backend::Alpha8Renderer::new(target, width as usize, height as usize, options.antialias, &mut self.state);
    let result = walker.render_validated(&composition, frame, width, height, options, &mut backend);
    self.drawn = backend.finish();
    self.walker = walker;
    if result.is_err() {
      self.walker = Default::default();
      self.state = Default::default();
      self.static_bitmap = None;
      self.row_bounds_pool.clear();
    }
    result
  }
}

fn composition_uses_luma_matte(composition: &Composition) -> bool {
  composition
    .layers
    .iter()
    .chain(composition.assets.iter().flat_map(|asset| asset.layers.iter()))
    .any(|layer| matches!(layer.matte, Some(3 | 4)))
}

/// Every frame that any test of the crate draws goes through this: no pixel
/// that isn't what it was, or clear, lies outside the box.
#[cfg(test)]
fn assert_drawn_holds_changes<T: Copy + Default + PartialEq>(drawn: crate::PixelRect, pixels: &[T], before: Option<&[T]>, width: u32, height: u32) {
  let (x0, x1) = (drawn.x as usize, (drawn.x + drawn.width) as usize);
  let (y0, y1) = (drawn.y as usize, (drawn.y + drawn.height) as usize);
  assert!(x1 <= width as usize && y1 <= height as usize, "{drawn:?} leaves {width} by {height}");
  for (y, row) in pixels.chunks_exact(width as usize).take(height as usize).enumerate() {
    let was = |x: usize| before.map_or(T::default(), |before| before[y * width as usize + x]);
    let inside = if (y0..y1).contains(&y) { x0..x1 } else { 0..0 };
    let changed = row.iter().enumerate().find(|&(x, &pixel)| !inside.contains(&x) && pixel != was(x));
    assert!(changed.is_none(), "({}, {y}) was drawn outside {drawn:?}", changed.map_or(0, |(x, _)| x));
  }
}
