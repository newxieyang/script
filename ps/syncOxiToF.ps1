<#
.SYNOPSIS
    同步 D:\git\oxi 下的代码到 F:\git\oxi，只拷代码：跳过 .git、IDE 缓存和构建产物。

.DESCRIPTION
    用 robocopy 按目录/文件名排除规则做增量复制。默认只增不删（/E），
    不会删除 F:\git\oxi 里已有的其它目录，避免误删历史数据。

    -Mirror          改用 /MIR，删除目标中“源端已不存在”的文件（源端没有的东西才会删；
                     被排除的文件仍保留，需配合 -PurgeExcluded 才会清理）。
    -PurgeExcluded   删除目标里残留的 .git / IDE 缓存 / 构建产物（默认不做，需确认）。
    -DryRun          只列出将要复制/删除的内容（robocopy /L），不改动磁盘。
    -Force           与 -Mirror / -PurgeExcluded 一起用时跳过确认提示。

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File ps\syncOxiToF.ps1

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File ps\syncOxiToF.ps1 -DryRun

.EXAMPLE
    # 连目标里旧的 .git / build 目录一起清掉
    powershell -NoProfile -ExecutionPolicy Bypass -File ps\syncOxiToF.ps1 -PurgeExcluded
#>
[CmdletBinding()]
param(
    [string]$Source      = 'D:\git\oxi',
    [string]$Destination = 'F:\git\oxi',
    [switch]$Mirror,
    [switch]$PurgeExcluded,
    [switch]$DryRun,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

# --------------------------- 排除规则（可按项目调整） ---------------------------

# 目录名：VC 元数据、IDE 缓存、各种构建/中间产物目录
$ExcludedDirs = @(
    '.git', '.svn', '.hg',
    '.vs', '.idea', '.vscode', '.gradle', '.settings', '.metadata', '.cache',
    'bin', 'obj', 'out', 'target',
    'build', 'build_*', 'build_temp', 'cmake-build-*', 'cmake-build_*',
    '_build*', 'CMakeFiles', 'CMakeScripts',
    'Debug', 'Release', 'x64', 'x86', 'ipch',
    '__pycache__', '.pytest_cache', '.mypy_cache', '.tox', 'node_modules'
)

# 文件名：IDE 用户文件、编译中间/产物、日志与系统杂项
$ExcludedFiles = @(
    '*.suo', '*.user', '*.userosscache', '*.sln.docstates', '*.vcxproj.user',
    '*.aps', '*.ncb', '*.opendb', '*.VC.db', '*.VC.opendb', '*.qmake.stash',
    '*.o', '*.obj', '*.a', '*.lib', '*.so', '*.so.*', '*.dylib',
    '*.dll', '*.exe', '*.pdb', '*.ilk', '*.idb', '*.exp', '*.tlog',
    '*.pch', '*.gch', '*.class', '*.jar', '*.war',
    '*.pyc', '*.pyo', '*.log', '*.tmp', '*.temp', '*.bak', '*.cache',
    '*.orig', '*.rej', '*.swp', '*.lock',
    '.DS_Store', 'Thumbs.db', 'desktop.ini'
)

# ------------------------------- 前置检查 --------------------------------------

if (-not (Test-Path -LiteralPath $Source -PathType Container)) {
    throw "源目录不存在: $Source"
}
if (-not (Test-Path -LiteralPath $Destination -PathType Container)) {
    if ($DryRun) {
        Write-Host "[DryRun] 目标目录不存在，实际执行时会创建: $Destination"
    } else {
        New-Item -ItemType Directory -Path $Destination -Force | Out-Null
        Write-Host "[创建] $Destination"
    }
}

$sourceFull = [IO.Path]::GetFullPath($Source).TrimEnd('\')
$destFull   = [IO.Path]::GetFullPath($Destination).TrimEnd('\')
if ($sourceFull -ieq $destFull) {
    throw "源目录与目标目录不能相同: $sourceFull"
}
if ($destFull.StartsWith($sourceFull + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw "目标目录不能位于源目录内部: $destFull"
}

# ------------------------------- 复制阶段 --------------------------------------

$copyArgs = @($sourceFull, $destFull)
if ($Mirror) { $copyArgs += '/MIR' } else { $copyArgs += '/E' }
$copyArgs += @(
    '/COPY:DAT', '/DCOPY:DAT',
    '/R:2', '/W:2', '/MT:16',
    '/NFL', '/NDL', '/NP',
    '/XF'
) + $ExcludedFiles + @('/XD') + $ExcludedDirs
if ($DryRun) { $copyArgs += '/L' }

Write-Host "==== 同步代码 $sourceFull -> $destFull ===="
Write-Host ("模式: " + $(if ($DryRun) { 'DryRun（只列出，不改动）' } elseif ($Mirror) { 'Mirror（会删除目标中源端已无的文件）' } else { '增量复制（不删除目标已有文件）' }))
Write-Host "排除目录: $($ExcludedDirs -join ', ')"
Write-Host "排除文件: $($ExcludedFiles -join ', ')"
Write-Host ""

& robocopy @copyArgs
$rc = $LASTEXITCODE
# robocopy 0..7 是正常完成；>=8 才是错误
if ($rc -ge 8) {
    throw "robocopy 失败，退出码 $rc"
}
Write-Host "robocopy 完成，退出码 $rc（0=无变化，1-7=有复制/删除，>=8=错误）"

# --------------------------- 可选：清理目标残留 ---------------------------------

if ($PurgeExcluded) {
    Write-Host ""
    Write-Host "==== 扫描目标里的 .git / IDE 缓存 / 构建产物 ===="

    $dirs = @(Get-ChildItem -LiteralPath $destFull -Recurse -Force -Directory -ErrorAction SilentlyContinue |
        Where-Object {
            $item = $_
            if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { return $false }
            @($ExcludedDirs | Where-Object { $item.Name -like $_ }).Count -gt 0
        } | Sort-Object { $_.FullName.Length } -Descending)

    $files = @(Get-ChildItem -LiteralPath $destFull -Recurse -Force -File -ErrorAction SilentlyContinue |
        Where-Object {
            $item = $_
            if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { return $false }
            @($ExcludedFiles | Where-Object { $item.Name -like $_ }).Count -gt 0
        })

    Write-Host "命中目录 $($dirs.Count) 个，文件 $($files.Count) 个。"
    if ($DryRun) {
        $dirs | Select-Object -First 30 | ForEach-Object { Write-Host "  [目录] $($_.FullName)" }
        $files | Select-Object -First 30 | ForEach-Object { Write-Host "  [文件] $($_.FullName)" }
        if ($dirs.Count + $files.Count -gt 60) { Write-Host "  ...（仅显示前 30 个）" }
        Write-Host "[DryRun] 未删除任何内容。"
    } elseif ($dirs.Count + $files.Count -gt 0) {
        if (-not $Force) {
            $answer = Read-Host "确认删除以上 $($dirs.Count + $files.Count) 项？（输入 Y 确认）"
            if ($answer -notmatch '^[Yy]$') {
                Write-Host "已取消清理。"
                return
            }
        }
        foreach ($d in $dirs) {
            Remove-Item -LiteralPath $d.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
        foreach ($f in $files) {
            Remove-Item -LiteralPath $f.FullName -Force -ErrorAction SilentlyContinue
        }
        Write-Host "已清理目标中的排除项。"
    } else {
        Write-Host "目标中没有需要清理的排除项。"
    }
}

Write-Host "同步完成。"
