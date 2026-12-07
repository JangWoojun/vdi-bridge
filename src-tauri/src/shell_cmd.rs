//! 명령 미리보기용 인용 규칙. 실행 API는 제공하지 않는다.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shell {
    PowerShell,
    Zsh,
}
pub fn quote(shell: Shell, arg: &str) -> Result<String, &'static str> {
    if arg.chars().any(char::is_control) {
        return Err("제어 문자가 들어 있습니다.");
    }
    let escaped = match shell {
        Shell::PowerShell => {
            if arg.contains(['‘', '’', '‚', '‛', '“', '”', '„']) {
                return Err("PowerShell에서 해석할 수 있는 곡선 따옴표가 들어 있습니다.");
            }
            arg.replace('\'', "''")
        }
        Shell::Zsh => arg.replace('\'', "'\\''"),
    };
    Ok(format!("'{escaped}'"))
}
use anyhow::{ensure, Result};
use std::path::Path;
#[derive(Clone, Copy, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Check,
    Apply,
    Review,
    Commit,
}
pub struct Target<'a> {
    pub repo: &'a Path,
    pub patch: &'a Path,
    pub hash: &'a str,
    pub branch: &'a str,
    pub tree: &'a str,
}
pub fn generate(shell: Shell, action: Action, target: Target<'_>, message: &str) -> Result<String> {
    use anyhow::Context;
    let q = |s: &str| quote(shell, s).map_err(anyhow::Error::msg);
    let repo = q(target
        .repo
        .to_str()
        .context("저장소 경로를 읽을 수 없습니다.")?)?;
    let patch = q(target
        .patch
        .to_str()
        .context("패치 경로를 읽을 수 없습니다.")?)?;
    let branch = q(target.branch)?;
    let msg = q(message)?;
    let hash = target.hash;
    let tree = target.tree;
    ensure!(
        action != Action::Commit || !message.trim().is_empty(),
        "커밋 메시지를 입력하세요."
    );
    match shell {
        Shell::Zsh => {
            let mut script = format!(
                r#"(
  set -eu
  repo={repo}
  patch={patch}
  g() {{ command git -C "$repo" "$@"; }}
  root=$(g rev-parse --show-toplevel)
  [[ "$root" -ef "$repo" ]] || exit 1
  gitdir=$(g rev-parse --path-format=absolute --git-common-dir)
  zmodload zsh/system
  : >> "$gitdir/vdibridge.lock"
  zsystem flock -t 0 -f lockfd "$gitdir/vdibridge.lock"
  branch=$(g symbolic-ref -q HEAD || g rev-parse --verify HEAD)
  [[ "$branch" = {branch} ]] || exit 1
"#
            );
            match action {
                Action::Check | Action::Apply => {
                    script.push_str(&format!(r#"  dirty=$(g status --porcelain --untracked-files=all --ignore-submodules=none)
  [[ -z "$dirty" ]] || {{ print -u2 '저장소 변경 사항을 먼저 보존하세요.'; exit 1; }}
  tree=$(g write-tree)
  [[ "$tree" = '{tree}' ]] || exit 1
  digest=$(shasum -a 256 < "$patch")
  [[ "${{digest%% *}}" = '{hash}' ]] || {{ print -u2 '패치 해시가 다릅니다.'; exit 1; }}
  g apply --check --index --whitespace=nowarn -- "$patch"
"#));
                    if action == Action::Apply {
                        script.push_str("  g apply --index --whitespace=nowarn -- \"$patch\"\n  g diff --cached --stat\n");
                    }
                }
                Action::Review => script.push_str("  g diff --no-ext-diff --no-textconv --cached\n"),
                Action::Commit => script.push_str(&format!("  tree=$(g write-tree)\n  [[ \"$tree\" = '{tree}' ]] || exit 1\n  g -c user.useConfigOnly=true commit -m {msg}\n")),
            }
            script.push(')');
            Ok(script)
        }
        Shell::PowerShell => {
            let mut script = format!(
                "& {{\n$ErrorActionPreference = 'Stop'\n$repo = {repo}\n$patch = {patch}\n"
            );
            script.push_str(r#"
function Invoke-Git([string[]]$argv) {
  $words = foreach ($word in (@('-C', $repo) + $argv)) {
    '"' + (($word -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
  }
  $info = New-Object System.Diagnostics.ProcessStartInfo
  $info.FileName = (Get-Command git.exe -CommandType Application | Select-Object -First 1).Source
  $info.Arguments = $words -join ' '
  $info.UseShellExecute = $false
  $info.RedirectStandardOutput = $true
  $info.StandardOutputEncoding = [Text.Encoding]::UTF8
  $proc = [Diagnostics.Process]::Start($info)
  try {
    $out = $proc.StandardOutput.ReadToEnd()
    $proc.WaitForExit()
    $LASTEXITCODE = $proc.ExitCode
    if ($LASTEXITCODE -ne 0) { throw "Git 종료 코드 $LASTEXITCODE" }
    $out.TrimEnd([char[]]"`r`n")
  } finally { $proc.Dispose() }
}
$root = Invoke-Git @('rev-parse','--show-toplevel')
if ([IO.Path]::GetFullPath($root) -ne [IO.Path]::GetFullPath($repo)) { throw '대상 저장소가 다릅니다.' }
$gitdir = Invoke-Git @('rev-parse','--path-format=absolute','--git-common-dir')
$lock = [IO.File]::Open((Join-Path $gitdir 'vdibridge.lock'), 'OpenOrCreate', 'ReadWrite', 'ReadWrite')
try {
$lock.Lock(0,1)
try { $branch = Invoke-Git @('symbolic-ref','-q','HEAD') }
catch { $branch = Invoke-Git @('rev-parse','--verify','HEAD') }
"#);
            script.push_str(&format!(
                "if ($branch -cne {branch}) {{ throw '대상 브랜치가 다릅니다.' }}\n"
            ));
            match action {
                Action::Check | Action::Apply => {
                    script.push_str(include_str!("terminal/hash.ps1"));
                    script.push_str(&format!(r#"if (Invoke-Git @('status','--porcelain','--untracked-files=all','--ignore-submodules=none')) {{ throw '저장소 변경 사항을 먼저 보존하세요.' }}
if ((Invoke-Git @('write-tree')) -ne '{tree}') {{ throw '검토한 인덱스가 다릅니다.' }}
if ((Get-BridgeFileHash $patch) -ne '{hash}') {{ throw '패치 해시가 다릅니다.' }}
Invoke-Git @('apply','--check','--index','--whitespace=nowarn','--',$patch)
"#));
                    if action == Action::Apply {
                        script.push_str("Invoke-Git @('apply','--index','--whitespace=nowarn','--',$patch)\nInvoke-Git @('diff','--cached','--stat')\n");
                    }
                }
                Action::Review => script.push_str("Invoke-Git @('diff','--no-ext-diff','--no-textconv','--cached')\n"),
                Action::Commit => script.push_str(&format!("if ((Invoke-Git @('write-tree')) -ne '{tree}') {{ throw '검토한 인덱스가 다릅니다.' }}\nInvoke-Git @('-c','user.useConfigOnly=true','commit','-m',{msg})\n")),
            }
            script.push_str("} finally { $lock.Dispose() }\n}");
            Ok(script)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_literals() {
        assert_eq!(quote(Shell::PowerShell, "it's").unwrap(), "'it''s'");
        assert_eq!(quote(Shell::Zsh, "it's").unwrap(), "'it'\\''s'");
        assert!(quote(Shell::PowerShell, "x’y").is_err());
    }
}

#[cfg(test)]
mod powershell_tests {
    use super::*;
    #[test]
    fn quotes_native_arguments_and_stops_on_failure() -> Result<()> {
        let name = "한 글 ' \" $` (경로)";
        let target = || Target {
            repo: Path::new(name),
            patch: Path::new(name),
            hash: "abc",
            tree: "def",
            branch: "refs/heads/main",
        };
        let script = generate(Shell::PowerShell, Action::Apply, target(), "")?;
        let mut prev = 0;
        for stage in [
            "GetFullPath",
            "$lock.Lock",
            "--porcelain",
            "Get-BridgeFileHash $patch",
            "'apply','--check'",
            "'apply','--index'",
            "'diff','--cached'",
        ] {
            let n = script.find(stage).unwrap();
            assert!(n >= prev);
            prev = n;
        }
        assert!(script.contains("if ($LASTEXITCODE -ne 0) { throw"));
        assert!(script.contains("$repo = '한 글 '' \" $` (경로)'"));
        assert!(!script.contains("'commit'") && !script.contains("'push'"));
        let commit = generate(Shell::PowerShell, Action::Commit, target(), name)?;
        assert!(commit.contains("'commit','-m','한 글 '' \" $` (경로)'"));
        Ok(())
    }
}
