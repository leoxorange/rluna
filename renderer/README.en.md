# Luna 3D renderer

[简体中文](README.md) | English

## Viewport and F12

Build from the repository root on Windows x64 and start the viewer.

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
.\target\luna3d.exe renderer/assets/study.obj
```

**Open file** or **O** loads an OBJ or Blender file. The solid viewport uses face shading and base colors. Drag to orbit and scroll to zoom. The CPU/CUDA dropdown affects the viewport and subsequent renders. **Render** or **F12** starts a separate process, with a progressive image, photon and sample counts, and a progress bar. The viewer stays usable. Plain models use the current orbit and zoom with a square crop. A scene camera takes precedence.

F12 uses 1024 × 1024 pixels, 128 samples per pixel, up to four indirect bounces and 16,777,216 photons for caustics when applicable. Close the result window or press Escape during tracing to cancel. Completed jobs write `Luna-<timestamp>.png` in the working directory.

### Blender import

Only `.blend` files require a local Blender installation. Set `LUNA_BLENDER` to the absolute path of blender.exe for nonstandard installations. Tested with Blender 5.2. The [background importer](importers/blender.py) disables script auto-execution and exports evaluated meshes, instances, split normals, active UVs, slots and directly connected Principled BSDF image textures. With an active camera it exports perspective framing, background color, sun and point lights. Area and spot lights use a point approximation. Without a camera it uses automatic framing and default lighting.

Bake procedural textures before importing. Complex shaders, volume rendering, animation sequences, orthographic cameras and Cycles-specific settings are outside the conversion subset. Luna renders the converted scene. F12 reuses the files in `%TEMP%\Luna-*`. They can be removed after closing the associated windows.

## Offline rendering

| [Glass and water](assets/glass.obj) | [Opaque materials and soft shadows](assets/study.obj) |
| --- | --- |
| ![Glass](glass.png) | ![Study](study.png) |

Run in the repository root on Windows. Use `--backend=auto|cpu|cuda` to select a compute backend. Auto tries CUDA first and uses the CPU if initialization fails.

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
.\target\luna3d.exe --still renderer/assets/glass.obj --output=renderer/glass.png
.\target\luna3d.exe --still renderer/assets/study.obj --size=988 --samples=160 --output=renderer/study.png
.\target\luna3d.exe --still renderer/assets/cube.obj --draft --output=target/cube.png
```

The standalone entry `renderer/still.luna` runs the same [pipeline](offline/offline.luna) without the `--still` flag. With no file it loads the glass example. Explicit models default to `target/still.png`. Use `--output=file.png` to choose another existing directory. The quality controls are `--size=1316`, `--samples=384` and `--photons=402653184`. Use `--photons=0` to disable caustics. `--draft` sets 658 pixels, 32 samples and 25,165,824 photons and defaults to `target/still-draft.png`. Explicit values override the preset. `--preview` opens the result after saving.

Set `--bounces=0..16` to control indirect lighting. The default is four. Zero keeps direct lighting and refraction.

### Scene files

OBJ and MTL files use `vn`, `mtllib`, `usemtl`, `newmtl`, `Kd`, `Ks`, `Ke`, `Ns`, `Ni`, `Tf`, `d`, `Tr` and basic `illum` transparency defaults. Plain models are fitted automatically with Y up. Add `#luna_scene file.scene` to the OBJ to keep world coordinates, with Z up. OBJ references are relative to the OBJ. The command-line override `--scene=file.scene` is relative to the working directory.

Use one directive per line as in [study.scene](assets/study.scene). Colors are linear RGB. `camera` takes eye XYZ, target XYZ, up XYZ, focal length in frame widths and normalized principal point XY. `sky`, `ground` and `ambient` take RGB. `sun` takes propagation direction, RGB, angular radius tangent and caustic weight. `point` takes position, intensity RGB and radius. `panel` takes direction, RGB and angular width for environment reflections. Lights can repeat.

See [glass.mtl](assets/glass.mtl) for optional `#luna_boundary inside outside`, `#luna_dispersion red blue` and `#luna_bump strength horizontal vertical`. A shared boundary uses one surface between two named dielectric media. [export.luna](export.luna) regenerates the example OBJ only. Neither the profile nor the photograph is used for rendering.

[Luna builds a BVH](offline/bvh.luna) and [uploads](offline/upload.luna) triangle, material, camera and light records. [CUDA](kernels/still.cu) traces rays and stores refracted directional light in per-triangle photon maps. Point lights provide direct illumination. CPU and CUDA share the same path tracer. It uses GGX microfacets, Smith masking, Schlick Fresnel, cosine-weighted diffuse bounces, Russian roulette and a bounded random walk for subsurface scattering. Emissive geometry is visible to indirect rays without explicit light sampling.

- The OBJ importer reads independent `vt` indices. Texture paths are relative to the MTL. Images supported by Windows GDI+ include PNG, JPEG and BMP. Sampling uses wrapping and bilinear filtering. Color maps are decoded from sRGB.
- Use `Pm`, `Pr`, `Pc`, `Pcr`, `Ps`, `aniso` for metallic, roughness, coat, coat roughness, sheen and anisotropy. Supported maps include `map_Kd`, `map_Ks`, `map_Pr`, `map_Pm`, `map_Ke`, `map_d`, `map_AO`, `norm` (tangent-space) and `bump` (height).
- `#luna_alpha 1` controls cutout opacity with a 0.5 threshold. `#luna_transmission 0.9` overrides the dielectric weight. `#luna_sss 0.65 0.12 0.06 0.03` gives the weight and RGB mean free paths in scene units. Use closed meshes with a consistent material.

[interop.luna](platform/interop.luna) registers a BGRA8 D3D11 texture with CUDA. The preview copies device memory into the mapped array, unmaps it and copies the texture to the swap chain. F12 separately reads back progressive images for its overlay. These tests require compatible CUDA and D3D11 devices. The second test remaps and checks all pixels of six frames at two sizes.

```powershell
.\target\still.exe --draft --check-dx
.\target\release\lunac.exe renderer/test_dx.luna --console -o target/test_dx.exe -r
```

## Viewport options

Load one Wavefront OBJ file on Windows and inspect it with interactive orbit controls. With no file, the viewer displays a trefoil with 600 vertices and 1,200 triangles. The top right selector shows which compute backend drew the frame.

## Run from the repository root

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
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

- **Model loading**. [obj.luna](importers/obj.luna) and [trefoil.luna](examples/trefoil.luna) produce the same [indexed mesh](scene/mesh.luna). OBJ geometry supports `v` and `f`, signed position indices, slash-separated face entries and triangle fans for convex polygons. Declare vertices before referencing them. Triangulate concave faces before import. Imported geometry is centered and scaled to radius 3.5, lit per face and shown from both sides. The preview uses MTL diffuse colors. Vertex normals, transparency and scene lighting are evaluated offline. Invalid models or arguments exit with status 2.
- **Rendering**. [render.luna](viewport/render.luna) selects a backend. The [CPU path](viewport/cpu.luna) transforms and clips faces and builds [scanline bands](viewport/raster.luna). GUI workers run depth tests in eight-row tiles. The [CUDA path](platform/cuda.luna) dynamically loads `nvcuda.dll` and uploads geometry once. [Three kernels](kernels/scene.cu) transform shared vertices, clip and rasterize one triangle per block, then resolve colors at the window DPI. An atomic maximum compares reciprocal depth with a face index tie-breaker. Buffers grow as needed.
- **Window**. [viewer.luna](viewport/viewer.luna) handles input, camera motion, frame pacing, text and presentation. Use `--no-hud` or press H to hide the overlay and allow shared texture presentation. Text, CPU pixel tests and incompatible devices use the host buffer. Direct3D 11 / DXGI presentation with GDI fallback is independent of the compute backend.

## Deployment and kernel changes

Ship the [bin](bin/) folder containing the CPU DLL and both PTX files next to the executable. Include `importers/blender.py` for optional Blender import. Repository executables in `target/` can also load the files from `renderer/`. The CPU DLL uses Windows system libraries. CUDA requires a driver and GPU supporting PTX 7.0 and sm_75. Rebuild the modules with `.\renderer\kernels\build.ps1` using Clang with NVPTX and lld-link. No CUDA Toolkit is required.

## Tests and timing

Run `.\renderer\tests\regression.ps1` for CPU image tests. Add `-Cuda`, `-Windows` or `-Blender $env:LUNA_BLENDER` for GPU parity, UI and Blender tests.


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
