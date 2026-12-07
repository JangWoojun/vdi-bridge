if (@(Invoke-BridgeGit status --porcelain --untracked-files=all --ignore-submodules=none).Count) { throw '저장소에 변경 사항이 있습니다. 먼저 보존하세요.' }
$head = Invoke-BridgeGit rev-parse 'HEAD^{tree}'
[IO.File]::WriteAllBytes($patchFile, [Convert]::FromBase64String($cfg.patch))
if ((Get-BridgeFileHash $patchFile) -ne $cfg.sha256) { throw '패치 SHA-256이 다릅니다.' }
$env:GIT_INDEX_FILE = $indexFile
if ((Select-BridgeTree $head) -ne $cfg.base_tree) { throw '기대 기준 트리가 다릅니다. 패치를 적용하지 않았습니다.' }
Invoke-BridgeGit apply --cached --binary --whitespace=nowarn -- $patchFile
if ((Invoke-BridgeGit write-tree) -ne $cfg.target_tree) { throw '패치 목표 트리가 다릅니다.' }
Remove-Item Env:GIT_INDEX_FILE
Invoke-BridgeGit apply --check --index --binary --whitespace=nowarn -- $patchFile
Invoke-BridgeGit apply --index --binary --whitespace=nowarn -- $patchFile
$actual = Invoke-BridgeGit write-tree
$env:GIT_INDEX_FILE = $indexFile
if ((Select-BridgeTree $actual) -ne $cfg.target_tree) { throw '적용 결과가 다릅니다. 스테이징 상태를 검토하세요.' }
Invoke-BridgeGit update-ref ("refs/vdibridge/" + $cfg.peer + "/baseline") $cfg.target_tree
Publish-Line 'VDIBRIDGE-ACK/1' @{package_id=$cfg.id;manifest_sha256=$cfg.manifest;target_tree=$cfg.target_tree}
