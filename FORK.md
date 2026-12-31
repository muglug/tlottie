# This branch

`oxapp` is upstream's `main` with a few additions, one commit each:

- `CPURenderer::drawn`: the box of the pixels that the last call drew on. `RenderOptions::same_buffer`: clear only its rows.

Run the tests in release, `cargo test --release`: in a debug build some of `src/tests/dos.rs` go over their time and memory budgets.
Three of them fail in release too, here as upstream: `clipped_dashed_round_join_zigzag_stays_bounded`,
`nested_track_matte_target_surfaces_stay_bounded` and `renderer_rejects_large_canvas_before_allocating_fallback`.
