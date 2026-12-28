# GPUI D3D11 shader bytecode

These 16 unmodified DXBC objects are the Windows release output of
[`gpui_renderer_d3d11` 0.3.0](https://crates.io/crates/gpui_renderer_d3d11/0.3.0)
([Apache-2.0](LICENSE-APACHE)). Source: [Launchy run 52281943052](https://github.com/beta-tank/launchy/actions/runs/52281943052),
commit `7f2d3bd8f5d403e7505afc46583b9881e269816d`, build artifact `18045278468`.
The crate supports `GPUI_SHADERS_DIR` on hosts without `fxc.exe`.

When updating the renderer, build the locked project on Windows with
`GPUI_SHADERS_DIR` unset and `cargo build --locked --release -p launchy-ui`.
Copy just the 16 `.cso` files from the renderer's Cargo `OUT_DIR` here.
Review the HLSL, license and build flags (`fxc /O3`, `vs_4_1` and `ps_4_1`),
update the source and bytecode hashes in `scripts/package.py` and record the
new provenance. The bytecode hash covers each ASCII filename followed by its
raw bytes, in filename order. The ZIP includes the crate's license in
`THIRD-PARTY.txt`.
