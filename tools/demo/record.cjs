// npm run dev 실행 후 NODE_PATH에 playwright가 있는 경로를 지정한다.
// node tools/demo/record.cjs 1 (1~6은 상황별 영상, 7은 요약 영상)
const { chromium } = require("playwright");
const fs = require("node:fs");
const { join } = require("node:path");
const { tmpdir } = require("node:os");
const { execFileSync } = require("node:child_process");
const assert = require("node:assert/strict");
const films = [
  [
    "01-setup-and-connect",
    "[상황 1] 처음 시작하기 — 역할 설정, 사설망 페어링, 프로젝트 연결",
    "역할을 고르고 사설망으로 두 PC를 등록한 뒤 VDI 프로젝트를 연결해요.",
    1920,
    1080,
  ],
  [
    "02-mac-to-vdi-via-host",
    "[상황 2] Mac에서 개발한 코드 → Windows 호스트 → VDI 적용",
    "Windows 호스트를 거쳐 패치를 보내고 완료 코드를 Mac으로 돌려보내요.",
    1920,
    1080,
  ],
  [
    "03-vdi-drift-and-reverse-sync",
    "[상황 3] VDI(사내 GitLab Pull) 변경 확인 & Mac으로 역방향 동기화",
    "사내 GitLab에서 받은 변경을 확인하고 Mac에서 커밋해요.",
    1920,
    1080,
  ],
  [
    "04-offline-clipboard-and-terminal",
    "[상황 4] 사설망 없이 완전 오프라인 복붙, 파일 전달 & 터미널 적용",
    "파일이나 전달 코드를 열고 앱과 외부 터미널에서 적용하는 방법을 살펴봐요.",
    1440,
    900,
  ],
  [
    "05-file-share-and-shared-folders",
    "[기능] 일반 파일, 폴더 전송 & 읽기 전용 공유 폴더",
    "PDF와 폴더를 한 번에 보내고 상대가 필요한 파일만 받아 가게 해요.",
    1920,
    1080,
  ],
  [
    "06-project-settings-and-history",
    "[기능] 프로젝트별 전달 설정 바꾸기, 이력 확인 & 충돌 복구",
    "전달 방법을 바꾼 뒤 이력에서 패치 상태와 다음 할 일을 확인해요.",
    1440,
    900,
  ],
  [
    "demo-workflow",
    "Mac에서 VDI까지 한 번에 보기",
    "Mac에서 보낸 패치가 VDI에 적용됐는지 완료 코드로 확인해요.",
    1600,
    900,
  ],
];
async function main() {
  const n = Number(process.argv[2]),
    [file, title, subtitle, width, height] = films[n - 1];
  const dir = fs.mkdtempSync(join(tmpdir(), "vdi-film-"));
  const trace = process.env.DEMO_TRACE
    ? JSON.parse(fs.readFileSync(process.env.DEMO_TRACE))
    : require("./terminal-fixture.cjs")(dir);
  if (n === 4) trace.offline = require("./offline.cjs")(dir, trace);
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({
      viewport: { width, height },
      locale: "ko-KR",
    });
    page.setDefaultTimeout(3500);
    await page.addInitScript((t) => (window.demoTrace = t), trace);
    await page.goto("http://127.0.0.1:1420/tools/demo/index.html?" + n);
    const mac = page.frameLocator("[name=mac]"),
      host = page.frameLocator("[name=vdi]");
    const b = (f, name) => f.getByRole("button", { name, exact: true }).first(),
      txt = (f, name) => f.getByText(name, { exact: true }).first();
    await b(mac, "프로젝트").waitFor();
    assert.ok(
      await page.evaluate(
        async () =>
          (await document.fonts.load("650 26px Pretendard", "연결")).length,
      ),
    );
    await page.evaluate(
      ([t, s]) => {
        document.querySelector("h1").textContent = t;
        document.querySelector("#intro p").textContent = s;
      },
      [title, subtitle],
    );
    for (const f of page.frames().filter((f) => f.name()))
      await f.addStyleTag({
        content: "html{scroll-padding-top:95px} body{zoom:.94}",
      });
    const manifest = [];
    let id = 0,
      step = 0,
      first = false;
    const delay = (ms) => page.waitForTimeout(ms);
    async function frame(seconds) {
      const name = String(++id) + ".png";
      await page.screenshot({ path: join(dir, name) });
      manifest.push("file '" + name + "'", "duration " + seconds);
    }
    async function center(loc) {
      await loc.waitFor();
      const scroll = await loc.evaluate((e) => {
        const r = e.getBoundingClientRect();
        if (r.top >= 97 && r.bottom <= innerHeight - 30) return false;
        e.scrollIntoView({ block: "center", behavior: "smooth" });
        return true;
      });
      if (scroll) {
        for (let i = 0; i < 4; i++) {
          await delay(75);
          await frame(0.08);
        }
        await delay(300);
      }
    }
    async function cap(label, caption) {
      first = true;
      step++;
      console.log(n, step, label);
      await page.evaluate(
        ([badge, caption]) => {
          document.querySelector("small").textContent = badge;
          const line = document.querySelector("footer p");
          line.textContent = caption;
          const box = line.getBoundingClientRect();
          if (
            box.right > innerWidth ||
            box.bottom > innerHeight ||
            box.height > 48
          )
            throw Error("자막이 한 줄을 벗어났습니다.");
        },
        [step + " / " + [6, 6, 6, 6, 6, 5, 4][n - 1] + "   " + label, caption],
      );
    }
    async function point(loc, seconds) {
      await center(loc);
      const r = await loc.boundingBox();
      assert.ok(r);
      await page.evaluate(
        ([x, y]) => {
          const p = document.querySelector("#ring");
          p.style.left = x + "px";
          p.style.top = y + "px";
          p.hidden = false;
        },
        [r.x + Math.min(r.width * 0.8, r.width - 5), r.y + r.height / 2],
      );
      await frame(first ? Math.max(2, seconds) : seconds);
      first = false;
      await page.locator("#ring").evaluate((e) => (e.hidden = true));
    }
    async function act(loc, action, hold = 2.6, lead = 1.08) {
      await point(loc, lead);
      await action();
      await delay(350);
      await frame(hold);
    }
    const click = (loc, hold, lead) => act(loc, () => loc.click(), hold, lead);
    const press = (f, name, hold, lead) => click(b(f, name), hold, lead);
    const choice = (f, name, hold, lead) => click(txt(f, name), hold, lead);
    const select = (loc, value) => act(loc, () => loc.selectOption(value));
    async function type(loc, value) {
      await point(loc, 1.08);
      await loc.focus();
      for (const k of [0.15, 0.55, 1]) {
        await loc.fill(value.slice(0, Math.ceil(value.length * k)));
        await frame(k === 1 ? 2.56 : 0.16);
      }
    }
    async function see(loc, time = 2.64) {
      await center(loc);
      await frame(time);
      first = false;
    }
    const clip = () =>
      page.evaluate(() => localStorage.getItem("demo-clipboard"));
    async function terminal(key) {
      const { script, report, output } = trace[key];
      assert.equal(await clip(), script);
      const el = page.locator("#terminal");
      await point(el, 1.08);
      await el.evaluate((e, s) => {
        e.textContent = "PS C:\\work\\payments-api> " + s;
        e.scrollTop = e.scrollHeight;
      }, script);
      if (key === "apply") {
        await el.evaluate((e, s) => {
          const lines = s.split("\n"),
            index = lines.findIndex(
              (l) => l.includes("apply") && l.includes("--index"),
            );
          if (index >= 0) {
            e.textContent =
              "PS C:\\work\\payments-api>  [붙여넣은 명령 중 적용 단계]\n\n" +
              lines.slice(index, index + 4).join("\n");
            e.scrollTop = 0;
          }
        }, script);
      }
      await frame(1.16);
      await el.evaluate((e, text) => {
        e.textContent =
          "PS C:\\work\\payments-api>  [붙여넣은 명령 실행]\n\n" + text;
        e.scrollTop = 0;
      }, report);
      await page.evaluate(
        (t) => localStorage.setItem("demo-clipboard", t),
        output,
      );
      await frame(3.2);
    }
    const diff = mac.locator(".diff").first(),
      badge = mac.locator("article .title");
    const incoming = async () => {
      await press(mac, "받은 항목", 0.56);
      await type(mac.getByLabel("코드 붙여넣기"), await clip());
      await press(mac, "코드 가져오기");
    };
    // 시작 화면을 준비한 뒤 인트로부터 프레임을 저장한다.
    if (n === 1) {
      await b(mac, "기기·설정").click();
      await b(host, "기기·설정").click();
    }

    if (n === 4) await b(mac, "받은 항목").click();
    if (n === 5) {
      await b(mac, "파일 공유").click();
      await b(host, "파일 공유").click();
    }
    await delay(400);
    await frame(2.08);
    await page.locator("#intro").evaluate((e) => (e.hidden = true));
    if (n === 1) {
      await cap(
        "역할 고르기",
        "왼쪽 Mac은 작업용 PC로 두고 오른쪽 호스트는 중간 전달 PC로 바꿔요.",
      );
      await see(mac.getByText(/^작업용 PC .*Git 저장소 있음/));
      await click(host.getByText(/^중간 전달 PC .*Windows 호스트/));
      await cap(
        "호스트 수신 켜기",
        "호스트에 표시된 사내망 주소를 고르고 수신을 시작해요.",
      );
      await choice(host, "192.168.10.31:47321", 2.52, 2);
      await press(host, "수신 시작");
      await cap(
        "접속 정보 옮기기",
        "호스트에서 복사한 접속 정보 한 줄을 Mac에 붙여 넣어요.",
      );
      await press(host, "내 접속 정보 1줄 복사", 2.52, 2);
      await type(mac.getByLabel("상대 접속 정보 1줄 붙여넣기"), await clip());
      await cap(
        "지문 승인",
        "접속 확인을 누르고 두 화면의 기기 지문이 같은지 확인해요.",
      );
      await click(txt(host, "내 기기 지문과 인증 정보"), 2.52, 2);
      await press(mac, "접속 확인", 2.64);
      await click(
        mac.getByRole("checkbox", { name: /상대에게 직접 받은/ }),
        0.64,
      );
      await press(mac, "지문 승인");
      await cap(
        "프로젝트 연결",
        "Mac에서 사설망 바로 전송을 고르고 작업할 저장소를 열어요.",
      );
      await choice(mac, "사설망 바로 전송", 2.52, 2);
      await press(mac, "로컬 저장소 선택");
      await cap(
        "VDI 기준 맞추기",
        "VDI에서 명령을 실행한 뒤 출력된 한 줄을 Mac에 넣어 연결해요.",
      );
      await press(mac, "VDI 기준 확인 PowerShell 명령 복사", 2.52, 2);
      await terminal("link");
      await type(
        mac.getByLabel("VDI에서 출력된 1줄 붙여넣기"),
        trace.link.output,
      );
      await press(mac, "불러오기");
      await press(mac, "기준 비교 후 연결", 0.28);
      await see(b(mac, "이 프로젝트 설정 바꾸기"), 2.56);
    }
    if (n === 2 || n === 7) {
      await cap(
        "보낼 변경 선택",
        n === 7
          ? "마지막 동기화 이후에 바뀐 코드를 호스트로 보내요."
          : "Mac에서 마지막 동기화 이후에 바뀐 코드를 골라요.",
      );
      const range = mac
        .locator(".option")
        .filter({ hasText: "마지막 동기화 이후" });
      if (n !== 7) await click(range, 2.6, 2);
      if (n === 2)
        await cap(
          "호스트로 보내기",
          "패키지를 보내면 오른쪽 호스트의 받은 항목에 도착해요.",
        );
      await press(mac, "패키지 만들어 host-win11에 보내기", 2.68, 2);
      // 받은 항목 목록을 다시 열면 방금 도착한 패키지가 표시된다.
      await press(host, "받은 항목", n === 2 ? 2.64 : 0.24);
      await cap(
        "호스트에서 열기",
        "호스트에서 받은 패키지를 열고 VDI에 붙여 넣을 명령을 복사해요.",
      );
      await click(host.locator(".row").first(), 2.64, 2);
      await press(host, "VDI PowerShell 적용 명령 복사");
      if (n === 2)
        await cap(
          "VDI에 적용",
          "VDI에서 명령을 실행하면 변경이 스테이징되고 완료 코드가 나와요.",
        );
      if (n === 2) {
        await see(host.locator("article .title"), 3.2);
      }
      await terminal("apply");
      if (n === 2) {
        await press(mac, "받은 항목", 2.64);
        await click(
          mac.locator(".row").filter({ hasText: "확인 대기" }).first(),
        );
        await see(badge, 3.2);
      }
      await cap(
        "완료 코드 가져오기",
        "VDI에서 나온 완료 코드 한 줄을 Mac의 받은 항목에 넣어요.",
      );
      if (n === 2) {
        await type(mac.getByLabel("코드 붙여넣기"), await clip());
        await press(mac, "코드 가져오기");
      } else {
        await press(mac, "받은 항목", 0.56);
        await press(mac, "클립보드에서 추가", 2.52);
        await press(mac, "코드 가져오기");
      }
      await cap(
        "동기화 완료",
        "기준을 갱신하면 확인 대기였던 패키지가 동기화 완료로 바뀌어요.",
      );
      await press(mac, "반영하고 기준 갱신", n === 7 ? 0.48 : 2.6, 2);
      await see(badge, n === 2 ? 3.4 : 2.52);
      assert.match(await badge.innerText(), /동기화 완료/);
    }
    if (n === 3) {
      await cap(
        "VDI 기준 확인",
        "Mac에서 기준 확인 명령을 복사해 오른쪽 VDI에서 실행해요.",
      );
      await press(mac, "VDI 기준 확인 PowerShell 명령 복사", 2.64, 2);
      await terminal("drift");
      await cap(
        "변경 요약 읽기",
        "DRIFTED 아래에 바뀐 파일 이름과 추가하거나 지운 줄 수가 나와요.",
      );
      await frame(3.44);
      await cap(
        "변경분 내보내기",
        "내보내기 명령을 실행한 뒤 VDI에 나온 전달 코드를 복사해요.",
      );
      await press(mac, "VDI 변경분 내보내기 PowerShell 명령 복사", 2.64, 2);
      await terminal("reverse");
      await cap(
        "Mac에서 검토",
        "전달 코드를 열고 재시도 횟수가 4에서 6으로 바뀐 줄을 확인해요.",
      );
      await incoming();
      await see(diff, 3.2);
      await cap(
        "검사하고 적용",
        "패치 검사를 통과하면 변경을 인덱스에 적용해요.",
      );
      await press(mac, "패치 검사", 2.64, 2);
      await press(mac, "인덱스에 적용");
      await cap(
        "로컬 커밋",
        "스테이징한 내용을 확인하고 커밋 메시지를 적어 Mac에 기록해요.",
      );
      await press(mac, "스테이징한 변경 확인", 2.64, 2);
      await type(
        mac.getByLabel("커밋 메시지", { exact: true }),
        "재시도 횟수 조정",
      );
      await click(
        mac.getByRole("checkbox", { name: /스테이징한 변경과/ }),
        0.5,
      );
      await press(mac, "로컬 커밋");
    }
    if (n === 4) {
      await cap(
        "파일로 가져오기",
        "사설망이 없어도 파일 열기에서 .vdibridge 패키지를 가져올 수 있어요.",
      );
      await press(mac, "파일 열기", 2.52, 2);
      await cap(
        "앱에서 적용",
        "바뀐 줄을 확인한 뒤 패치를 검사하고 인덱스에 적용해요.",
      );
      await see(diff, 2.52);
      await press(mac, "패치 검사");
      await press(mac, "인덱스에 적용");
      await cap(
        "코드로 가져오기",
        "이번에는 같은 시작 상태에서 전달 코드를 열고 터미널로 적용해 봐요.",
      );
      await press(mac, "클립보드에서 추가", 2.52, 2);
      await press(mac, "코드 가져오기");
      await cap(
        "외부 셸 선택",
        "패치 검사를 마치고 터미널 명령에서 PowerShell과 zsh 명령을 확인해요.",
      );
      await press(mac, "패치 검사", 2.52, 2);
      await press(mac, "터미널 명령", 0.64);
      const shell = mac.locator('article select:has(option[value="zsh"])');
      await act(shell, () => shell.selectOption("power_shell"), 0.56);
      await press(mac, "검사 명령 보기");
      await act(shell, () => shell.selectOption("zsh"), 0.56);
      await cap(
        "적용 명령 실행",
        "검사 후 적용 명령을 복사해 zsh에서 실행하고 바뀐 파일 수를 확인해요.",
      );
      await press(mac, "검사 후 적용 명령 복사", 2.64, 2);
      assert.equal(await clip(), trace.offline.commands.zsh.apply);
      await page.locator("#terminal").evaluate((e, t) => {
        e.hidden = false;
        e.previousSibling.hidden = false;
        e.textContent = "% " + t;
      }, trace.offline.commands.zsh.apply);
      await page
        .locator("#terminal")
        .evaluate((e) => (e.scrollTop = e.scrollHeight));
      await frame(1.2);
      await page
        .locator("#terminal")
        .evaluate((e, t) => (e.textContent = t + "\n%"), trace.offline.output);
      await frame(3.2);
      await page.locator("#terminal").evaluate((e) => {
        e.hidden = true;
        e.previousSibling.hidden = true;
      });
      await cap(
        "적용 결과 확인",
        "앱에서 결과를 확인한 뒤 변경 확인 명령과 커밋 명령을 살펴봐요.",
      );
      await press(mac, "적용 결과 확인", 2.64, 2);
      await press(mac, "변경 확인 명령 보기"); // 커밋 준비는 역방향 동기화 편에서 보여 준다. 여기서는 네 번째 명령 미리보기로 이어 간다.
      await mac
        .getByLabel("커밋 메시지", { exact: true })
        .fill("재시도 횟수 조정");
      await mac.getByRole("checkbox", { name: /스테이징한 변경과/ }).check();
      await press(mac, "커밋 명령 보기");
    }
    if (n === 5) {
      await cap(
        "보낼 항목 고르기",
        "Mac에서 PDF를 고르고 함께 보낼 폴더를 추가해요.",
      );
      await press(mac, "파일 선택", 2.64, 2);
      await press(mac, "폴더 추가");
      await cap(
        "호스트로 보내기",
        "보내기를 누르면 호스트의 전송 목록에 수락 대기가 떠요.",
      );
      await press(mac, "2개 보내기", 2.64, 2);
      await see(b(host, "수락"));
      await cap(
        "같은 이름 처리",
        "이미 같은 이름의 파일이 있으면 어떻게 받을지 먼저 골라요.",
      );
      await select(host.getByLabel("같은 이름의 파일을 받을 때"), "rename");
      await cap(
        "수락하고 받기",
        "수락을 누르고 전송이 끝나면 받은 편지함에서 파일 이름을 확인해요.",
      );
      await point(b(host, "수락"), 2);
      await b(host, "수락").click();
      for (let i = 0; i < 8; i++) {
        await delay(230);
        await frame(0.32);
      }
      await see(host.getByText("screens/home.png", { exact: true }).last(), 3);
      await cap("내 폴더 공개", "Mac에서 읽기 전용으로 공개할 폴더를 골라요.");
      await press(mac, "내 폴더 공개", 2.64, 2);
      await cap(
        "상대 폴더에서 받기",
        "호스트에서 공유 목록을 열고 필요한 파일만 골라 받아요.",
      );
      await press(host, "공유 목록 조회", 2.64, 2);
      await press(host, "project-docs");
      await press(host, "받기");
      await see(host.locator("li").filter({ hasText: "guide.pdf" }).first());
    }
    if (n === 6) {
      await cap(
        "프로젝트 설정 열기",
        "현재 선택한 payments-api의 전달 설정을 열어요.",
      );
      await press(mac, "이 프로젝트 설정 바꾸기", 2.64, 2);
      await cap(
        "상대 환경과 전달 방법",
        "상대에도 앱이 있으면 클립보드나 파일, 사설망 중에서 고를 수 있어요.",
      );
      for (const label of [
        "상대에도 앱 설치됨",
        "클립보드 복사",
        ".vdibridge 파일 저장",
        "사설망 바로 전송",
      ])
        await choice(mac, label);
      await cap(
        "다른 프로젝트 확인",
        "admin-web으로 바꾸면 이 프로젝트에 저장한 클립보드 설정이 보여요.",
      );
      await select(mac.getByLabel("현재 프로젝트"), "1");
      await press(mac, "이 프로젝트 설정 바꾸기");
      await cap(
        "완료와 확인 대기",
        "이력에서 완료된 패키지와 상대의 확인을 기다리는 패키지를 각각 열어 봐요.",
      );
      await press(mac, "이력", 2.64, 2);
      for (const label of ["동기화 완료", "확인 대기"])
        await click(mac.locator(".row").filter({ hasText: label }).first());
      await cap(
        "충돌 복구",
        "충돌한 파일을 정리해 스테이징한 뒤 적용 결과 확인을 눌러요.",
      );
      await click(
        mac.locator(".row").filter({ hasText: "충돌 파일 생성됨" }).first(),
        2.64,
        2,
      );
      await see(mac.locator("article .warn").last(), 3.2);
    }
    manifest.push("file '" + id + ".png'");
    fs.writeFileSync(join(dir, "frames"), manifest.join("\n") + "\n");
    const out =
      (n === 7 ? "docs/assets/readme/" : "docs/demo/") + file + ".mp4";
    execFileSync(process.env.FFMPEG || "ffmpeg", [
      "-y",
      "-loglevel",
      "error",
      "-f",
      "concat",
      "-safe",
      "0",
      "-i",
      join(dir, "frames"),
      "-vf",
      "fps=25",
      "-c:v",
      "libx264",
      "-threads",
      "4",
      "-preset",
      "veryfast",
      "-crf",
      "19",
      "-pix_fmt",
      "yuv420p",
      "-movflags",
      "+faststart",
      out,
    ]);
  } finally {
    await browser.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}
main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
