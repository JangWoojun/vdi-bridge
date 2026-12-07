$actual = Invoke-BridgeGit write-tree
foreach ($path in @(Invoke-BridgeGit diff --cached --no-renames --name-only)) {
    if ($cfg.paths -cnotcontains $path) { throw "패키지 밖의 변경이 있습니다. 스테이징을 다시 확인하세요: $path" }
}
$env:GIT_INDEX_FILE = $indexFile
if ((Select-BridgeTree $actual) -ne $cfg.target_tree) { throw '검토한 목표 트리와 다릅니다.' }
Remove-Item Env:GIT_INDEX_FILE
[IO.File]::WriteAllText($patchFile,$cfg.message,(New-Object Text.UTF8Encoding($false)))
Invoke-BridgeGit -c user.useConfigOnly=true commit -F $patchFile
