$ErrorActionPreference = 'Stop'
$cfg = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('__CONFIG__')) | ConvertFrom-Json
$gitExe = (Get-Command git -CommandType Application | Select-Object -First 1).Source
function Invoke-BridgeGit {
    $result = & $gitExe --no-pager --literal-pathspecs -c core.quotepath=false @args
    if ($LASTEXITCODE -ne 0) { throw "Git 작업 실패 ($LASTEXITCODE): $($args[0])" }
    $result
}
function Publish-Line($prefix, $value) {
    $line = $prefix + ' ' + (ConvertTo-Json -InputObject $value -Compress -Depth 5)
    try { Set-Clipboard -Value $line -ErrorAction Stop } catch { Write-Warning '아래 한 줄을 직접 복사하세요.' }
    $line
}
function Remove-Omitted {
    foreach ($path in $cfg.omit) { Invoke-BridgeGit update-index --force-remove -- $path }
}
function Select-BridgeTree($tree, $checkFiles = $true) {
    Invoke-BridgeGit read-tree $tree
    Remove-Omitted
    foreach ($row in @(Invoke-BridgeGit ls-files --stage)) {
        $meta, $path = $row -split "`t",2
        if (!$path -or $path.StartsWith('"')) { throw '지원하지 않는 파일 이름입니다.' }
        if ($path -match '(?i)(^|/)(node_modules|build|target|dist|\.ssh|\.aws|\.npmrc|\.netrc|credentials(\.json)?|\.gitmodules|\.gnupg|secrets\.(json|ya?ml)|\.env[^/]*|id_(dsa|rsa|ed25519|ecdsa)[^/]*|[^/]*\.(pem|key|p12|pfx))(/|$)') {
            Invoke-BridgeGit update-index --force-remove -- $path
        } elseif ($checkFiles -and ($meta -notmatch '^100(644|755) ' -or (Invoke-BridgeGit check-attr --cached filter -- $path) -match ': lfs$')) {
            throw "LFS 파일, 링크 또는 서브모듈을 제외한 뒤 다시 연결하세요: $path"
        }
    }
    Invoke-BridgeGit write-tree
}
if ($env:GIT_INDEX_FILE -or $env:GIT_DIR -or $env:GIT_WORK_TREE) { throw '기본 Git 저장소 터미널에서 실행하세요.' }
$oldEncoding = [Console]::OutputEncoding
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$indexFile = Join-Path ([IO.Path]::GetTempPath()) ('vdibridge-' + [guid]::NewGuid() + '.index')
$patchFile = $indexFile + '.patch'
try {
    $root = Invoke-BridgeGit rev-parse --show-toplevel
    if (!$root) { throw 'Git 저장소에서 실행하세요.' }
    Push-Location -LiteralPath $root
    try {
__BODY__
    } finally { Pop-Location }
} finally {
    Remove-Item Env:GIT_INDEX_FILE -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $indexFile,($indexFile+'.lock'),$patchFile -Force -ErrorAction SilentlyContinue
    [Console]::OutputEncoding = $oldEncoding
}
