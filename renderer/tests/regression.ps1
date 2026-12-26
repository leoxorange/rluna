# 从仓库根目录运行。默认无需独显和 Blender，可选测试两个后端、窗口和导入器。
param([switch]$Cuda, [switch]$Windows, [string]$Blender)
$ErrorActionPreference = 'Stop'
$dir = 'target/render-tests'
New-Item -ItemType Directory -Force $dir | Out-Null
$studio = '.\target\renderer-tests.exe'
& .\target\release\lunac.exe renderer/main.luna --console -o $studio
if ($LASTEXITCODE) { throw 'Compile failed' }
Add-Type -AssemblyName System.Drawing

# 文件路径包含空格，以便同时检查命令行、MTL 路径和图像解码。
$tiles = [Drawing.Bitmap]::new(2, 2)
$tiles.SetPixel(0, 0, [Drawing.Color]::Red)
$tiles.SetPixel(1, 0, [Drawing.Color]::Green)
$tiles.SetPixel(0, 1, [Drawing.Color]::Blue)
$tiles.SetPixel(1, 1, [Drawing.Color]::Gold)
$tiles.Save("$pwd/$dir/color map.png", [Drawing.Imaging.ImageFormat]::Png)
$tiles.Dispose()
@'
mtllib model.mtl
usemtl Paint
v -1 -1 0
v 1 -1 0
v 1 1 0
v -1 1 0
vt 0 0
vt 1 0
vt 1 1
vt 0 1
f 1/1 2/2 3/-2 4/-1
'@ | Set-Content -Encoding ascii "$dir/model.obj"
@'
newmtl Paint
map_Kd color map.png
Pm 0.26
Pr 0.38
Ps 0.02
Pc 0.3
Pcr 0.19
aniso 0.42
'@ | Set-Content -Encoding ascii "$dir/model.mtl"

# 每个测试明确指定后端，禁止无意间退回 CPU。
function Invoke-SceneTest($file, $output, $depth, $device) {
    & $studio --still $file "--backend=$device" "--bounces=$depth" --size=128 --samples=16 --photons=0 --orbit=0,0,10 "--output=$dir/$output.png"
    if ($LASTEXITCODE) {throw "Failed to render $output"}
}

# 在网格中心区域统计像素差，排除文件元数据造成的假阳性。
function Measure-FrameDifference($left, $right) {
    $a = [Drawing.Bitmap]::new("$pwd/$dir/$left.png")
    $b = [Drawing.Bitmap]::new("$pwd/$dir/$right.png")
    $sum = 0
    foreach ($x in 32..95) {
        foreach ($y in 32..95) {
            $p = $a.GetPixel($x,$y)
            $q = $b.GetPixel($x,$y)
            $sum += [Math]::Abs($p.R-$q.R) + [Math]::Abs($p.G-$q.G) + [Math]::Abs($p.B-$q.B)
        }
    }
    $a.Dispose()
    $b.Dispose()
    $sum / (3*64*64)
}

Invoke-SceneTest "$dir/model.obj" color 4 cpu
$img = [Drawing.Bitmap]::new("$pwd/$dir/color.png")
$top = $img.GetPixel(47,47)
$bottom = $img.GetPixel(47,81)
$img.Dispose()
if ($top.R -le $top.B -or $bottom.B -le $bottom.R) {throw 'UV orientation or texture load failed'}
if ($Cuda) {
    Invoke-SceneTest "$dir/model.obj" device 4 cuda
    $errorPixels = Measure-FrameDifference color device
    if ($errorPixels -gt 2) {throw "CPU/CUDA mean difference $errorPixels"}
}
Invoke-SceneTest renderer/assets/study.obj direct 0 cpu
Invoke-SceneTest renderer/assets/study.obj indirect 4 cpu
if ((Measure-FrameDifference direct indirect) -lt 1) {throw 'No indirect lighting'}
@('mtllib model.mtl', 'usemtl Paint') + (Get-Content renderer/assets/cube.obj) | Set-Content -Encoding ascii "$dir/closed.obj"
@('newmtl Paint','Kd 0.9 0.3 0.15','Pr 0.4') | Set-Content -Encoding ascii "$dir/model.mtl"
Invoke-SceneTest "$dir/closed.obj" surface 4 cpu
Add-Content -Encoding ascii "$dir/model.mtl" '#luna_sss 1 0.23 0.11 0.04'
Invoke-SceneTest "$dir/closed.obj" scattering 4 cpu
if ((Measure-FrameDifference surface scattering) -lt 1) {throw 'No subsurface scattering'}
if ($Blender) {
    $env:LUNA_BLENDER = $Blender
    $file = "$dir/packed model.blend"
    & $Blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python renderer/tests/fixture.py -- $file
    if ($LASTEXITCODE) {throw 'Blender fixture failed'}
    Invoke-SceneTest $file blend 4 cpu
    $img = [Drawing.Bitmap]::new("$pwd/$dir/blend.png")
    $pixel = $img.GetPixel(68,61)
    $img.Dispose()
    if ($pixel.G -le $pixel.R) {throw 'Missing packed texture'}
}
if ($Windows) {
    & $studio --backend=cpu --ui-test renderer/assets/cube.obj
    if ($LASTEXITCODE) {throw 'Viewport or F12 failed'}
    $img = [Drawing.Bitmap]::new("$pwd/target/result.png")
    $middle = $img.GetPixel([int]($img.Width/2),[int]($img.Height/2))
    $img.Dispose()
    if ($middle.R -eq 23 -and $middle.G -eq 25 -and $middle.B -eq 30) {throw 'Blank render window'}
}
Write-Output 'Renderer regression tests passed'
