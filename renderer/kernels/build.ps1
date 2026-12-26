# 在项目根目录以外也可以重建全部计算模块，失败时保留已有二进制。
$ErrorActionPreference = 'Stop'
$renderer = Split-Path $PSScriptRoot
$out = Join-Path $renderer 'bin'
$tmp = Join-Path (Split-Path $renderer) 'target/luna-kernels'
New-Item -ItemType Directory -Force $out,$tmp | Out-Null
Push-Location $tmp
try {
    foreach ($name in 'scene','still') {
        $fp = if ($name -eq 'still') {'fast'} else {'off'}
        clang++ -std=c++17 -x cuda --cuda-device-only -nocudainc -nocudalib --cuda-gpu-arch=sm_75 -Xclang -target-feature -Xclang +ptx70 -S -O3 "-ffp-contract=$fp" "$PSScriptRoot/$name.cu" -o "$name.ptx"
        if ($LASTEXITCODE) {throw "Failed to compile $name"}
    }
    @('LIBRARY kernel32.dll','EXPORTS','CreateThread','WaitForMultipleObjects','CloseHandle','GetActiveProcessorCount') | Set-Content kernel.def -Encoding ascii
    @('LIBRARY msvcrt.dll','EXPORTS','pow','exp','floor','sin','log') | Set-Content math.def -Encoding ascii
    foreach ($module in 'math','kernel') {
        lld-link /lib /machine:x64 "/def:$module.def" "/out:$module.lib"
        if ($LASTEXITCODE) {throw "Failed to import $module"}
    }
    clang++ -c -O3 -std=c++17 -ffreestanding -fno-math-errno -o cpu.obj "$PSScriptRoot/cpu.cpp"
    if ($LASTEXITCODE) {throw 'CPU compilation failed'}
    lld-link /dll /noentry /nodefaultlib /Brepro /out:luna_cpu.dll cpu.obj math.lib kernel.lib
    if ($LASTEXITCODE) {throw 'CPU link failed'}
    Copy-Item -LiteralPath scene.ptx,still.ptx,luna_cpu.dll -Destination $out
} finally {
    Pop-Location
}
