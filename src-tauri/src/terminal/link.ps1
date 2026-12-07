$head = Invoke-BridgeGit rev-parse 'HEAD^{tree}'
$dirty = @(Invoke-BridgeGit status --porcelain --untracked-files=normal --ignore-submodules=none).Count
$env:GIT_INDEX_FILE = $indexFile
$actual = if ($head -eq $cfg.base_tree_oid) { $head } else { Select-BridgeTree $head $false }
if ($actual -eq $cfg.base_tree_oid) {
    Write-Host 'SYNCED  HEAD가 Mac의 기준과 같습니다.'
} else {
    Write-Host 'DRIFTED  HEAD가 Mac의 기준과 다릅니다.'
    try {
        Invoke-BridgeGit cat-file -e ($cfg.base_tree_oid + '^{tree}')
        Invoke-BridgeGit diff --no-ext-diff --no-textconv --stat $cfg.base_tree_oid $actual --
    } catch { Write-Warning '기준 트리를 읽을 수 없습니다. 시작 커밋과 마지막 커밋을 지정하거나 작업 폴더 범위를 선택하세요.' }
}
if ($dirty) { Write-Host "커밋하지 않은 변경이 있습니다 ($dirty). 스테이징이나 작업 폴더도 확인하세요." }
if ($cfg.connect) {
    $tree = $head
    if ($cfg.omit.Count) {
        Invoke-BridgeGit read-tree $head
        Remove-Omitted
        $tree = Invoke-BridgeGit write-tree
    }
    Invoke-BridgeGit update-ref ("refs/vdibridge/" + $cfg.device + "/baseline") $actual
    Publish-Line 'VDIBRIDGE-LINK/1' @{project=$cfg.project;device=$cfg.device;tree=$tree;omit=@($cfg.omit)}
}
