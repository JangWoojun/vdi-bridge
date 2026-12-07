// 실제 Git 저장소에서 통합 테스트가 실행한 명령과 출력만 촬영에 사용한다.
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
function fixture(tmp) {
  const pwsh = execFileSync("which", ["pwsh"], { encoding: "utf8" }).trim();
  const wrapper = path.join(tmp, "pwsh");
  fs.writeFileSync(
    wrapper,
    `#!/usr/bin/env node
const fs=require("node:fs");
const args=process.argv.slice(2);
const run=require("node:child_process").spawnSync(process.env.DEMO_PWSH,args,{encoding:"utf8"});
if(args.includes("-File") && !run.status){
  const report=run.stdout.trim();
  const output=report.split("\\n").find(line=>line.startsWith("VDIBRIDGE-")) || report;
  if(output.startsWith("VDIBRIDGE-") || output.startsWith("DRIFTED ")){
    const script=fs.readFileSync(args.at(-1),"utf8").split("\\n").slice(1).join("\\n");
    let packet;
    if(output.startsWith("VDIBRIDGE-ACK/1 ")){
      const path=require("node:path"), id=JSON.parse(output.slice(output.indexOf(" ")+1)).package_id;
      const mac=path.resolve(process.cwd(),"../../mac");
      const data=fs.readdirSync(mac).find(name=>fs.existsSync(path.join(mac,name,"packets",id+".vdibridge")));
      packet=fs.readFileSync(path.join(mac,data,"packets",id+".vdibridge")).toString("base64");
    }
    fs.appendFileSync(process.env.DEMO_RESULTS,JSON.stringify({script,output,report,packet})+"\\n");
  }
}
process.stdout.write(run.stdout||"");process.stderr.write(run.stderr||"");process.exit(run.status??1);
`,
    { mode: 0o755 },
  );
  const results = path.join(tmp, "results.jsonl");
  execFileSync(
    "cargo",
    ["test", "--locked", "terminal_scripts_execute_with_git"],
    {
      cwd: "src-tauri",
      env: {
        ...process.env,
        PATH: tmp + path.delimiter + process.env.PATH,
        DEMO_PWSH: pwsh,
        DEMO_RESULTS: results,
      },
    },
  );
  const [link, apply, drift, reverse] = fs
    .readFileSync(results, "utf8")
    .trim()
    .split("\n")
    .map(JSON.parse);
  if (!reverse.output.startsWith("VDIBRIDGE-VDI-PATCH/1 "))
    throw Error("역방향 실행 결과가 없습니다.");
  return { link, apply, drift, reverse };
}
module.exports = fixture;
