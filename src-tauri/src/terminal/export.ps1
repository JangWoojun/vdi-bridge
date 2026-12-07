$head = Invoke-BridgeGit rev-parse 'HEAD^{tree}'
$staged = Invoke-BridgeGit write-tree
$env:GIT_INDEX_FILE = $indexFile
switch ($cfg.range) {
    'commit_range' {
        $from = Invoke-BridgeGit rev-parse --verify --end-of-options ($cfg.from + '^{commit}')
        $to = Invoke-BridgeGit rev-parse --verify --end-of-options ($cfg.to + '^{commit}')
        $base = Select-BridgeTree $from
        $target = Select-BridgeTree $to
    }
    'staged' {
        $base = Select-BridgeTree $head
        $target = Select-BridgeTree $staged
    }
    default {
        $base = if ($cfg.range -eq 'since_sync') { $cfg.base_tree_oid } else { Select-BridgeTree $head }
        if ($cfg.range -eq 'since_sync') {
            try { Invoke-BridgeGit cat-file -e ($base + '^{tree}') }
            catch { throw 'VDI에 마지막 공통 기준 트리가 없습니다. 커밋 범위나 작업 폴더를 선택해 다시 내보내세요.' }
        }
        $null = Select-BridgeTree $staged
        Invoke-BridgeGit add -u -- .
        $target = Invoke-BridgeGit write-tree
    }
}
if ($base -eq $target) { throw '새 변경이 없습니다. 새 파일은 먼저 git add로 골라 주세요.' }
Invoke-BridgeGit diff --no-ext-diff --no-textconv --binary --full-index --src-prefix=a/ --dst-prefix=b/ "--output=$patchFile" $base $target --
if ((Get-Item -LiteralPath $patchFile).Length -gt 64MB) { throw '64 MiB가 넘습니다. 변경 범위를 줄이세요.' }
$hash = Get-BridgeFileHash $patchFile
$body = [Convert]::ToBase64String([IO.File]::ReadAllBytes($patchFile))
Invoke-BridgeGit update-ref ("refs/vdibridge/" + $cfg.peer + "/export") $target
Publish-Line 'VDIBRIDGE-VDI-PATCH/1' @{project=$cfg.project;peer=$cfg.peer;recipient=$cfg.recipient;epoch=$cfg.epoch;anchor=$cfg.base_tree_oid;base_tree=$base;target_tree=$target;sha256=$hash;patch=$body;range=$cfg.range}
