/// Per-frame rendering options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOptions {
  /// Clears the destination before rendering. Defaults to `true`.
  ///
  /// Disable this to composite the animation over the existing
  /// premultiplied destination pixels.
  pub clear: bool,
  /// The destination is the buffer of this renderer's last call. Defaults to
  /// `false`.
  ///
  /// The host may have changed pixels inside the box that call drew on
  /// ([`crate::CPURenderer::drawn`]), for instance to convert them in place.
  /// Everything outside it must still be as that call left it.
  ///
  /// Then [`Self::clear`] clears only the rows of that box instead of the whole
  /// buffer. It still clears everything when it can't rely on that: the size is
  /// another, the last call failed, or it did not clear.
  pub same_buffer: bool,
  /// Enables analytic edge antialiasing. Defaults to `true`.
  ///
  /// When disabled, coverage is thresholded to fully transparent or fully
  /// opaque at the 50% mark. This is faster for some span-heavy animations,
  /// but produces visibly jagged edges.
  pub antialias: bool,
  /// Maximum device-space curve-flattening error in pixels.
  ///
  /// The default is `0.125`, prioritizing visible geometric accuracy.
  /// Smaller values improve accuracy at a performance cost.
  pub curve_tolerance: f32,
  /// Renders only the animation's alpha mask.
  ///
  /// Output RGB channels are zero. Paint colors are skipped where possible,
  /// while paint opacity, edge coverage, masks, mattes, and layer compositing
  /// continue to determine the alpha channel.
  pub alpha_only: bool,
}

impl Default for RenderOptions {
  fn default() -> Self {
    Self {
      clear: true,
      same_buffer: false,
      antialias: true,
      curve_tolerance: 0.125,
      alpha_only: false,
    }
  }
}
