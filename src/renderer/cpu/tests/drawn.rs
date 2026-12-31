//! The box of what the last frame drew. `CPURenderer::render` and
//! `render_alpha8` themselves scan every frame of every test for a pixel that
//! changed outside it; here are the cases made to break that.
use crate::{CPURenderer, Composition, Limits, PixelRect, RenderOptions};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

const SAME_BUFFER: RenderOptions = RenderOptions {
  clear: true,
  same_buffer: true,
  antialias: true,
  curve_tolerance: 0.125,
  alpha_only: false,
};

fn renderer(json: &str) -> CPURenderer {
  CPURenderer::new(Composition::parse(json.as_bytes(), &Limits::default()).unwrap())
}

fn file(op: u32, layers: &str) -> String {
  format!(r#"{{"fr":30,"ip":0,"op":{op},"w":16,"h":16,"layers":[{layers}]}}"#)
}

/// A solid of `w` by `h` at `x`, `y`.
fn solid(more: &str, x: i32, y: i32, w: i32, h: i32) -> String {
  format!(r##"{{"ty":1,{more}"sw":{w},"sh":{h},"sc":"#336699","ip":0,"op":9,"ks":{{"p":{{"a":0,"k":[{x},{y}]}}}}}}"##)
}

/// `drawn` is these pixels, and no more than one column past them, which the
/// rasterizer visits at an edge that lies between two pixels.
#[track_caller]
fn assert_is(drawn: PixelRect, x: u32, y: u32, width: u32, height: u32) {
  let wider = drawn.width.wrapping_sub(width);
  assert!((drawn.x, drawn.y, drawn.height) == (x, y, height) && wider <= 1, "{drawn:?}, not {width} by {height} at {x}, {y}");
}

#[test]
fn it_is_what_was_drawn() {
  let mut pixels = [7u32; 256];
  let mut one = renderer(&file(1, &solid("", 3, 5, 4, 2)));
  assert!(one.drawn().is_empty(), "before the first call");
  one.render(0.0, &mut pixels, 16, 16, RenderOptions::default()).unwrap();
  assert_is(one.drawn(), 3, 5, 4, 2);
  let mut two = renderer(&file(1, &format!("{},{}", solid("", 1, 1, 2, 2), solid("", 10, 12, 3, 1))));
  two.render(0.0, &mut pixels, 16, 16, RenderOptions::default()).unwrap();
  assert_is(two.drawn(), 1, 1, 12, 12);
  let mut partly_outside = renderer(&file(1, &solid("", -4, 14, 6, 9)));
  partly_outside.render(0.0, &mut pixels, 16, 16, RenderOptions::default()).unwrap();
  assert_is(partly_outside.drawn(), 0, 14, 2, 2);
}

#[test]
fn it_is_empty_when_nothing_was_drawn_or_the_call_failed() {
  let mut pixels = [7u32; 256];
  let mut gone = renderer(&format!(r#"{{"fr":30,"ip":0,"op":20,"w":16,"h":16,"layers":[{}]}}"#, solid("", 3, 5, 4, 2)));
  gone.render(0.0, &mut pixels, 16, 16, SAME_BUFFER).unwrap();
  assert!(!gone.drawn().is_empty());
  gone.render(12.0, &mut pixels, 16, 16, SAME_BUFFER).unwrap();
  assert!(gone.drawn().is_empty() && gone.drawn() == PixelRect::default(), "its layer is over");
  assert_eq!(pixels, [0; 256]);
  gone.render(0.0, &mut pixels, 16, 16, SAME_BUFFER).unwrap();
  assert!(gone.render(0.0, &mut pixels[..9], 16, 16, SAME_BUFFER).is_err());
  assert!(gone.drawn().is_empty(), "it failed");
}

#[test]
fn it_is_no_larger_than_the_matte() {
  let layers = format!("{},{}", solid(r#""td":1,"#, 4, 6, 3, 2), solid(r#""tt":1,"#, 0, 0, 16, 16));
  let mut pixels = [0u32; 256];
  let mut matted = renderer(&file(1, &layers));
  matted.render(0.0, &mut pixels, 16, 16, RenderOptions::default()).unwrap();
  assert_is(matted.drawn(), 4, 6, 3, 2);
  let mut inverted = renderer(&file(1, &layers.replace(r#""tt":1"#, r#""tt":2"#)));
  inverted.render(0.0, &mut pixels, 16, 16, RenderOptions::default()).unwrap();
  assert_is(inverted.drawn(), 0, 0, 16, 16);
}

#[test]
fn the_same_buffer_is_cleared_no_further_than_the_rows_of_the_box() {
  // Two layers, so that it isn't static; the second one from frame 1.
  let json = format!(
    r#"{{"fr":30,"ip":0,"op":4,"w":16,"h":16,"layers":[{},{}]}}"#,
    solid("", 3, 5, 4, 2).replace(r#""op":9"#, r#""op":1"#),
    solid("", 9, 9, 2, 2).replace(r#""ip":0"#, r#""ip":1"#)
  );
  for is_static in [false, true] {
    let json = if is_static { file(1, &solid("", 3, 5, 4, 2)) } else { json.clone() };
    let mut renderer = renderer(&json);
    let mut pixels = [7u32; 256];
    renderer.render(0.0, &mut pixels, 16, 16, SAME_BUFFER).unwrap();
    assert_eq!(pixels[0], 0, "the first call clears it all");
    let mut alone = [0u32; 256];
    renderer.render(1.0, &mut alone, 16, 16, RenderOptions::default()).unwrap();
    renderer.render(0.0, &mut pixels, 16, 16, RenderOptions::default()).unwrap();
    // A pixel nobody drew is still there, so nothing went over it.
    pixels[0] = 7;
    renderer.render_frame(1.0, &mut pixels, 16, 16, SAME_BUFFER).unwrap();
    assert_eq!(pixels[0], 7, "static: {is_static}");
    pixels[0] = 0;
    assert_eq!(pixels, alone, "static: {is_static}");
    // Another size, and a call that did not clear: all of it again.
    let mut larger = [7u32; 512];
    renderer.render(1.0, &mut larger, 32, 16, SAME_BUFFER).unwrap();
    assert_eq!(larger[511], 0);
    renderer.render(1.0, &mut larger, 32, 16, RenderOptions { clear: false, ..SAME_BUFFER }).unwrap();
    larger[511] = 7;
    renderer.render(1.0, &mut larger, 32, 16, SAME_BUFFER).unwrap();
    assert_eq!(larger[511], 0);
  }
}

#[test]
fn the_alpha_of_a_luma_matte_goes_over_what_is_there() {
  let layers = format!("{},{}", solid(r#""td":1,"#, 4, 6, 3, 2), solid(r#""tt":3,"#, 0, 0, 16, 16));
  let mut renderer = renderer(&file(1, &layers));
  let mut alpha = [0u8; 256];
  renderer.render_alpha8(0.0, &mut alpha, 16, 16, RenderOptions::default()).unwrap();
  assert_ne!(alpha[6 * 16 + 4], 0);
  let mut over = [200u8; 256];
  renderer.render_alpha8(0.0, &mut over, 16, 16, RenderOptions { clear: false, ..SAME_BUFFER }).unwrap();
  assert_eq!(over[0], 200);
  assert!(over[6 * 16 + 4] > 200);
}

/// Deterministic xorshift.
struct Rng(u64);

impl Rng {
  fn below(&mut self, end: u64) -> u64 {
    self.0 ^= self.0 << 13;
    self.0 ^= self.0 >> 7;
    self.0 ^= self.0 << 17;
    self.0 % end
  }

  fn between(&mut self, low: i64, high: i64) -> i64 {
    low + self.below((high - low + 1) as u64) as i64
  }

  fn chance(&mut self, percent: u64) -> bool {
    self.below(100) < percent
  }

  /// A property that stands still or moves from frame 0 to 8.
  fn property(&mut self, dims: usize, low: i64, high: i64) -> String {
    let value = |rng: &mut Self| (0..dims).map(|_| format!("{}.{}", rng.between(low, high), rng.below(100))).collect::<Vec<_>>().join(",");
    let from = value(self);
    if self.chance(50) {
      return format!(r#"{{"a":0,"k":[{from}]}}"#);
    }
    let to = value(self);
    format!(r#"{{"a":1,"k":[{{"t":0,"s":[{from}],"i":{{"x":[0.5],"y":[1]}},"o":{{"x":[0.5],"y":[0]}}}},{{"t":8,"s":[{to}]}}]}}"#)
  }

  fn transform(&mut self) -> String {
    let (p, a, s, r, o) = (
      self.property(2, -10, 74),
      self.property(2, -8, 8),
      self.property(2, -160, 160),
      self.property(1, 0, 360),
      self.property(1, 0, 100),
    );
    format!(r#""p":{p},"a":{a},"s":{s},"r":{r},"o":{o}"#)
  }

  fn path(&mut self) -> String {
    let points = self.between(3, 6);
    let mut list = |low, high| (0..points).map(|_| format!("[{},{}]", self.between(low, high), self.between(low, high))).collect::<Vec<_>>().join(",");
    format!(r#"{{"a":0,"k":{{"c":true,"v":[{}],"i":[{}],"o":[{}]}}}}"#, list(-40, 40), list(-20, 20), list(-20, 20))
  }

  fn shapes(&mut self) -> String {
    let mut items = Vec::new();
    for _ in 0..self.between(1, 3) {
      items.push(match self.below(3) {
        0 => format!(r#"{{"ty":"rc","p":{},"s":{},"r":{}}}"#, self.property(2, -30, 30), self.property(2, 0, 70), self.property(1, 0, 20)),
        1 => format!(r#"{{"ty":"el","p":{},"s":{}}}"#, self.property(2, -30, 30), self.property(2, 0, 70)),
        _ => format!(r#"{{"ty":"sh","ks":{}}}"#, self.path()),
      });
    }
    let opacity = self.property(1, 0, 100);
    let gradient = |rng: &mut Self| {
      let stops = if rng.chance(50) { "0,0.9,0.1,0.2,1,0.1,0.3,0.8" } else { "0,0.9,0.1,0.2,1,0.1,0.3,0.8,0,1,1,0" };
      format!(
        r#""t":{},"g":{{"p":2,"k":{{"a":0,"k":[{stops}]}}}},"s":{},"e":{}"#,
        rng.between(1, 2),
        rng.property(2, -30, 30),
        rng.property(2, -30, 30)
      )
    };
    items.push(match self.below(4) {
      0 => format!(r#"{{"ty":"fl","r":{},"c":{{"a":0,"k":[0.2,0.6,0.4,1]}},"o":{opacity}}}"#, self.between(1, 2)),
      1 => format!(r#"{{"ty":"st","c":{{"a":0,"k":[0.8,0.1,0.4,1]}},"o":{opacity},"w":{},"lc":2,"lj":2}}"#, self.property(1, 0, 12)),
      2 => format!(r#"{{"ty":"gf","r":1,"o":{opacity},{}}}"#, gradient(self)),
      _ => format!(r#"{{"ty":"gs","o":{opacity},"w":{},"lc":1,"lj":1,{}}}"#, self.property(1, 0, 12), gradient(self)),
    });
    items.push(format!(r#"{{"ty":"tr",{}}}"#, self.transform().replace("-10", "0")));
    format!(r#"[{{"ty":"gr","it":[{}]}}]"#, items.join(","))
  }

  fn layers(&mut self, count: i64, compositions: bool) -> String {
    let mut layers = Vec::new();
    for ind in 1..=count {
      let mut more = String::new();
      if ind > 1 && self.chance(35) {
        more += &format!(r#""tt":{},"#, self.between(1, 4));
      }
      if self.chance(30) {
        let masks: Vec<_> = (0..self.between(1, 3))
          .map(|_| {
            format!(
              r#"{{"mode":"{}","inv":{},"pt":{},"o":{}}}"#,
              ["a", "s", "i", "f"][self.below(4) as usize],
              self.chance(30),
              self.path(),
              self.property(1, 0, 100)
            )
          })
          .collect();
        more += &format!(r#""hasMask":true,"masksProperties":[{}],"#, masks.join(","));
      }
      let (ip, op) = (self.between(0, 3), self.between(5, 9));
      let what = match self.below(if compositions { 4 } else { 3 }) {
        0 => format!(r##""ty":1,"sw":{},"sh":{},"sc":"#4488cc""##, self.between(1, 80), self.between(1, 80)),
        3 => format!(r#""ty":0,"refId":"inner","w":{},"h":{}"#, self.between(8, 64), self.between(8, 64)),
        _ => format!(r#""ty":4,"shapes":{}"#, self.shapes()),
      };
      layers.push(format!(r#"{{"ind":{ind},{more}"ip":{ip},"op":{op},"st":0,"ks":{{{}}},{what}}}"#, self.transform()));
    }
    layers.join(",")
  }
}

/// Files of every kind of layer, paint, mask and matte, at sizes on both sides
/// of the renderer's own thresholds, with and without clearing. Each frame is
/// scanned as it is drawn, and drawn again on the buffer of the one before.
#[test]
fn random_files_change_nothing_outside_it() {
  let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
  let mut drawn = 0;
  for case in 0..160 {
    let (inner, count) = (rng.layers(2, false), rng.between(1, 5));
    let json = format!(
      r#"{{"fr":30,"ip":0,"op":9,"w":64,"h":64,"assets":[{{"id":"inner","layers":[{inner}]}}],"layers":[{}]}}"#,
      rng.layers(count, true)
    );
    let composition = Composition::parse(json.as_bytes(), &Limits::default()).unwrap_or_else(|e| panic!("case {case}: {e:?}\n{json}"));
    let (width, height) = [(24, 40), (64, 64), (200, 130)][case % 3];
    let len = (width * height) as usize;
    let options = RenderOptions {
      antialias: case % 5 != 0,
      ..SAME_BUFFER
    };
    let whole = RenderOptions { same_buffer: false, ..options };
    // Two renderers with the same past, one that clears it all each time.
    let (mut keeps, mut clears) = (CPURenderer::new(composition.clone()), CPURenderer::new(composition.clone()));
    let (mut keeps_alpha, mut clears_alpha) = (CPURenderer::new(composition.clone()), CPURenderer::new(composition.clone()));
    let mut over = CPURenderer::new(composition);
    let (mut kept, mut kept_alpha) = (vec![3u32; len], vec![3u8; len]);
    for frame in (0..9).map(|frame| frame as f32) {
      keeps.render(frame, &mut kept, width, height, options).unwrap();
      let area = keeps.drawn().width * keeps.drawn().height;
      drawn += usize::from(area > 0 && area < width * height);
      let mut fresh = vec![3u32; len];
      clears.render(frame, &mut fresh, width, height, whole).unwrap();
      assert!(kept == fresh, "case {case}, frame {frame}: {json}");
      keeps_alpha.render_alpha8(frame, &mut kept_alpha, width, height, options).unwrap();
      let mut fresh_alpha = vec![3u8; len];
      clears_alpha.render_alpha8(frame, &mut fresh_alpha, width, height, whole).unwrap();
      assert!(kept_alpha == fresh_alpha, "alpha, case {case}, frame {frame}: {json}");
      over.render(frame, &mut vec![0x8040_2010; len], width, height, RenderOptions { clear: false, ..options }).unwrap();
      over.render_alpha8(frame, &mut vec![0x80; len], width, height, RenderOptions { clear: false, ..options }).unwrap();
    }
  }
  assert!(drawn > 300, "only {drawn} frames had a box that is neither empty nor all");
}
