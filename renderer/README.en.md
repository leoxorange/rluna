# Luna software 3D renderer

English | [简体中文](README.md)

The Windows demo draws a rotating trefoil knot with 600 vertices and 1,200 triangles. Luna computes geometry, lighting, clipping and scanline spans. The standard GUI library supplies the window, input, text and low-level pixel operations. Rendering runs on the CPU.

## Run

From the repository root in PowerShell, rebuild lunac with `cargo build --release` for the new hardware `sqrt` used in vector normalization. Then run

```powershell
.\target\release\lunac.exe renderer/main.luna -o target/luna3d.exe -r
```

For local builds, add `--cpu=native`. Optionally add `--fast-math` to enable fused multiply-add on supported processors. This can change rounding. Use the default build when distributing to unknown CPUs. See [numeric code generation](../docs/compiler.md#numeric-code-generation).

Launch the compiled demo again with `.\target\luna3d.exe`.

### Frame pacing and profiling

The viewer runs uncapped by default. Pass `--fps=60` to target 60 frames per second during automatic rotation or `--fps=0` to remove the limit. Rotation follows elapsed time. Pausing waits for input or a resize.

```powershell
.\target\luna3d.exe --fps=60
.\target\release\lunac.exe renderer/main.luna --cpu=native --console -o target/viewbench.exe -r -- --benchmark
.\target\viewbench.exe --benchmark --fps=60
.\target\release\lunac.exe renderer/main.luna --cpu=native --profile -o target/viewprof.exe -r -- --smoke
```

The benchmark closes after about three seconds of rotation and prints average frames submitted per second including drawing, presentation and waits. Keep the window size fixed and avoid interaction during the run. Display refresh can differ from the submission rate.

Build with `--profile` to report function names, calls and inclusive microseconds to stderr at normal exit. Use an uninstrumented build to measure FPS. The depth pass and large Float maps share the `--threads` limit of 1 to 16 tasks, with a default of 4. Use `--threads=1` for a serial comparison. Events and presentation stay on the main thread.

| Input | Action |
| --- | --- |
| Left drag | Pause rotation and orbit the model |
| Arrow keys | Rotate in small steps |
| Mouse wheel | Zoom |
| Space | Pause or resume rotation |
| R | Reset the view and resume rotation |
| H | Toggle the overlay |
| Esc | Close the window |

## Render a different mesh

In `main.luna`, replace `mesh = knot 60 10` with a call to your mesh generator. For example, this triangle faces the camera at zero rotation.

```luna
example =
    vertices = [e.vec (-2.0) (-1.5) 0.0, e.vec 0.0 1.5 0.0, e.vec 2.0 (-1.5) 0.0]
    e.Mesh {vertices = vertices, faces = [e.face 0 1 2 0.5]}
```

Use `mesh = example` in `main`. Faces take three zero-based indices followed by a tint from 0.0 (teal) to 1.0 (violet). Wind faces so the right-hand cross product points outward. A single triangle disappears as it rotates away because back faces are culled.

Call `e.render canvas mesh yaw pitch distance` between clearing the canvas and presenting the window. Angles are radians. The camera looks along positive Z with Y up. The model rotates about Y, then X, and moves forward by `distance`.

## How it works

- `engine.luna` transforms vertices, culls back faces, lights each face, clips against the near plane and projects to screen space.
- `raster.luna` splits triangles into horizontal bands. It keeps only the active bands for each scanline. The GUI runtime distributes blocks of eight rows across workers. Each worker reuses one row of depth and color storage. Each covered pixel keeps the greatest positive reciprocal depth, with the first span winning ties. Adjacent pixels with the same color are drawn together. The serial `visible` function remains a reference for geometry tests.
- `main.luna` generates the knot, handles window events and draws the overlay.

The renderer supports opaque, flat-shaded triangles. It samples once per logical pixel. Textures, transparency and antialiasing are outside this implementation.

## Verify

Run the geometry and visibility tests without opening a window.

```powershell
.\target\release\lunac.exe renderer/test.luna -o target/rtest.exe --console -r
```

Run the Windows demo test with its original knot mesh. It checks pixel coverage at three angles, sends input events through the viewer and exits automatically.

```powershell
.\target\release\lunac.exe renderer/main.luna -o target/renderer.exe --console -r -- --smoke
```
