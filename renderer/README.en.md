# Luna 3D renderer

[简体中文](README.md) | English

## Offline glass still life

![Glass, water and focused sunlight rendered by Luna](glass.png)

Run from the repository root on Windows with a compatible NVIDIA driver and GPU.

```powershell
cargo build --release
.\target\release\lunac.exe renderer/still.luna --console -o target/still.exe
.\target\still.exe
```

The default render writes [glass.png](glass.png) at 1316 × 1316, using 768 samples per pixel with three wavelength bands and 1,610,612,736 emitted photons. `--draft` writes a 658 × 658 image to `target/glass-test.png`. Use `--preview` to inspect the result in a window. Esc closes it.

[glass.luna](model/glass.luna) defines the revolved glass and water profiles. [still.luna](still.luna) sets the sun, camera and refractive indices. [still.cu](render/still.cu) traces photons onto the table and camera rays through dielectric boundaries, accounting for Fresnel reflection, absorption, total internal reflection and dispersion. The room, light sources and surface detail are procedural approximations. The reference photograph is never sampled. This scene uses analytic surfaces. The general OBJ viewer uses rasterization.

Ship [still.ptx](render/still.ptx) alongside the executable. To rebuild the kernel after editing the CUDA source, use an NVPTX-enabled Clang.

```powershell
clang++ -std=c++17 -x cuda --cuda-device-only -nocudainc -nocudalib --cuda-gpu-arch=sm_75 -Xclang -target-feature -Xclang +ptx70 -S -O3 -ffp-contract=fast renderer/render/still.cu -o renderer/render/still.ptx
```

[interop.luna](render/interop.luna) registers a BGRA8 D3D11 texture with CUDA. The preview copies device memory into the mapped array, unmaps it and copies the texture to the swap chain. Only PNG encoding needs a host readback. These tests require compatible CUDA and D3D11 devices. The second test remaps and checks all pixels of six frames at two sizes.

```powershell
.\target\still.exe --draft --check-dx
.\target\release\lunac.exe renderer/test_dx.luna --console -o target/test_dx.exe -r
```

## OBJ model viewer

Load one Wavefront OBJ file on Windows and inspect it while it rotates. With no file, the viewer displays a trefoil with 600 vertices and 1,200 triangles. The top left label shows which compute backend drew the frame.

## Run from the repository root

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna -o target/luna3d.exe
.\target\luna3d.exe renderer/assets/cube.obj
```

```powershell
.\target\luna3d.exe "D:\Models\my car.obj" --backend=cuda
.\target\luna3d.exe --backend=cpu --fps=60
```

- `--backend=auto` defaults to the first CUDA device and falls back to the CPU on setup or frame errors.
- `--backend=cuda` requires CUDA and exits with status 1 on failure. `--backend=cpu` skips driver loading.
- `--fps=N` limits automatic rotation to a target rate. The default, 0, is uncapped.

Drag with the left button to stop automatic rotation and orbit. Use the arrow keys for small steps and the wheel to zoom. Space pauses or resumes, R resets, H toggles the overlay and Esc closes the window. A paused window waits for input or a resize.

## Modules

[main.luna](main.luna) handles arguments and the lifetime of one rendering session per model.

- **Model loading**. [obj.luna](model/obj.luna) and [trefoil.luna](model/trefoil.luna) produce the same [indexed mesh](model/mesh.luna). OBJ geometry supports `v` and `f`, signed position indices, slash-separated face entries and triangle fans for convex polygons. Declare vertices before referencing them. Triangulate concave faces before import. Imported geometry is centered and scaled to radius 3.5, lit per face and shown from both sides. The loader ignores materials, textures and supplied normals. Invalid models or arguments exit with status 2.
- **Rendering**. [render.luna](render/render.luna) selects a backend. The [CPU path](render/cpu.luna) transforms and clips faces and builds [scanline bands](render/raster.luna). GUI workers run depth tests in eight-row tiles. The [CUDA path](render/cuda.luna) dynamically loads `nvcuda.dll` and uploads geometry once. [Three kernels](render/scene.cu) transform shared vertices, clip and rasterize one triangle per block, then resolve colors at the window DPI. An atomic maximum compares reciprocal depth with a face index tie-breaker. Buffers grow as needed.
- **Window**. [viewer.luna](window/viewer.luna) handles input, camera motion, frame pacing, text and presentation. Use `--no-hud` or press H to hide the overlay and allow shared texture presentation. Text, CPU pixel tests and incompatible devices use the host buffer. Direct3D 11 / DXGI presentation with GDI fallback is independent of the compute backend.

## Deployment and kernel changes

Ship the trusted [scene.ptx](render/scene.ptx) next to the executable. Binaries directly under `target/` or `renderer/` can also find the source tree's copy. The module targets `sm_75` with PTX 7.0 and needs a compatible NVIDIA driver and compute capability 7.5 or newer. Building and running the viewer requires no CUDA Toolkit. Only changes to [scene.cu](render/scene.cu) require regenerating PTX with an NVPTX-enabled Clang.

```powershell
clang++ -std=c++17 -x cuda --cuda-device-only -nocudainc -nocudalib --cuda-gpu-arch=sm_75 -Xclang -target-feature -Xclang +ptx70 -S -O3 -ffp-contract=off renderer/render/scene.cu -o renderer/render/scene.ptx
```

## Tests and timing

```powershell
.\target\release\lunac.exe renderer/test.luna --console -o target/rtest.exe -r
.\target\release\lunac.exe renderer/main.luna --cpu=native --console -o target/viewbench.exe
.\target\viewbench.exe --smoke
.\target\viewbench.exe --verify
.\target\viewbench.exe renderer/assets/cube.obj --verify
.\target\viewbench.exe --backend=cpu --benchmark
.\target\viewbench.exe --backend=cuda --benchmark
```

The [geometry and OBJ tests](test.luna) run without a window. Use `--console` for diagnostics and `--cpu=native` for local measurements. Omit the latter for distribution.

- `--smoke` samples coverage at three angles and exercises window input and shutdown.
- `--verify` requires CUDA and compares logical pixels before text at four camera positions, including a close-up. GPU depth keys use single precision while CPU depth uses double precision. Near-coplanar surfaces may differ. The test fails if more than 0.1% of any frame differs.
- `--benchmark` reports the actual backend and mean submitted frames per second over about three seconds, including rendering, readback, overlay, presentation and pacing waits. It excludes loading and driver setup. Use the same model, window size and DPI, without input or a frame cap. Monitor refresh rate may be lower. Use `--profile` separately to measure function costs.
