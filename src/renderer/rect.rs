/// A rectangle of output pixels: columns `x..x + width` of rows `y..y + height`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
  /// First column.
  pub x: u32,
  /// First row.
  pub y: u32,
  /// Number of columns.
  pub width: u32,
  /// Number of rows.
  pub height: u32,
}

impl PixelRect {
  /// Whether it holds no pixel.
  pub fn is_empty(&self) -> bool {
    self.width == 0 || self.height == 0
  }
}
