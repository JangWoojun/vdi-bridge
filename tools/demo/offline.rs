// 촬영용 임시 저장소에 실제 앱과 같은 셸 명령을 만든다.
#[path = "../../src-tauri/src/shell_cmd.rs"]
mod shell_cmd;
use shell_cmd::{generate, Action, Shell, Target};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    for shell in [Shell::Zsh, Shell::PowerShell] {
        for action in [Action::Check, Action::Apply, Action::Review, Action::Commit] {
            let target = Target {
                repo: args[1].as_ref(),
                patch: args[2].as_ref(),
                hash: &args[3],
                branch: "refs/heads/main",
                tree: if action == Action::Commit {
                    &args[5]
                } else {
                    &args[4]
                },
            };
            print!(
                "{}\0",
                generate(shell, action, target, "재시도 횟수 조정").unwrap()
            );
        }
    }
}
