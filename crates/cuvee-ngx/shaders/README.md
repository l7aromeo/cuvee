# The frame generator's shaders

`interp.hlsl` is the source of the compute passes Cuvee's NGX layer records
to make generated frames. The `.dxil` files beside it are Cuvee's own build
output, not files from a vendor. Each is one entry point of `interp.hlsl`
compiled with the open-source DirectX Shader Compiler, at the tag and commit
the justfile pins (`dxc_tag`, `dxc_commit`), with
`-T cs_6_0 -E <entry> -HV 2021 -O3`. The compiler signs each one, which
D3DMetal requires.

They are committed so that building the layer needs no shader compiler.
`cuvee-ngx` embeds them (`src/dxil.rs`).

- `just ngx-shaders` compiles them again after a change to `interp.hlsl`.
- `just check-ngx-shaders` compiles them into a temporary folder and fails
  if any differs from the committed file.
- `just dxc` builds the pinned compiler into `target/dxc`. Microsoft ships
  no macOS build of it.

`src/model.rs` computes what these passes compute, on the CPU, for the GPU
test to check them against. A change to a rule in `interp.hlsl` changes the
model in the same change.
