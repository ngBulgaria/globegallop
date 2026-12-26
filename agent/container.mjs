// Builds and tests a horse's code in a container that has no network, no keys and nothing of this machine but a copy of the
// game's code to read and a folder to build in: nobody has read that code yet.
import { spawn, execFileSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { homedir, userInfo } from "node:os";
import { join } from "node:path";

const PARTS = ["Cargo.toml", "Cargo.lock", "shared", "server", "loadtest", "horse-code", "riding-test", "horses"];
const LONGEST_S = 900;

/** The Rust image of the Dockerfile. */
const image = (repo) => /^FROM (rust:\S+)/m.exec(readFileSync(join(repo, "Dockerfile"), "utf8"))[1];

export class Container {
  /** `work`: a folder of its own for the copy and what is built; kept between runs, so the next one is quick. */
  constructor(repo, work) {
    this.repo = repo;
    this.work = work;
    this.source = join(work, "source");
    this.out = join(work, "out");
    rmSync(this.source, { recursive: true, force: true });
    for (const dir of [this.source, this.out, join(work, "target")]) mkdirSync(dir, { recursive: true });
    for (const part of PARTS) cpSync(join(repo, part), join(this.source, part), { recursive: true });
    // What it is built from is fetched here: inside there is no network.
    execFileSync("cargo", ["fetch", "--locked", "--quiet"], { cwd: repo, stdio: "inherit" });
  }

  /** The riding test of a horse with this code (null: as it is in the repository): { report } or { build: the compiler's words }. */
  async test(folder, code, seed) {
    const file = join(this.source, "horses", folder, "ride.rs");
    const own = join(this.repo, "horses", folder, "ride.rs");
    if (code !== null) writeFileSync(file, code);
    else if (existsSync(own)) cpSync(own, file);
    else rmSync(file, { force: true });
    const json = join(this.out, "report.json");
    rmSync(json, { force: true });
    const number = String(Number(folder.slice(0, 2)));
    const said = await this.run(["cargo", "build", "--release", "--offline", "--locked", "--quiet", "-p", "gallop-riding-test"]);
    if (said.code !== 0) return { build: said.text };
    const ridden = await this.run(["/target/release/gallop-riding-test", number, "--seed", String(seed), "--json", "/out/report.json"]);
    if (!existsSync(json)) return { build: `The riding test broke off (${ridden.code}):\n${ridden.text}` };
    return { report: JSON.parse(readFileSync(json, "utf8")) };
  }

  run(command) {
    const { uid, gid } = userInfo();
    const cargo = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
    const name = `gallop-ride-${process.pid}`;
    const args = [
      "run", "--rm", "--name", name, "--network", "none", "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
      "--pids-limit", "512", "--memory", "6g", "--user", `${uid}:${gid}`,
      "--tmpfs", "/tmp", "--tmpfs", `/cargo:uid=${uid},gid=${gid}`,
      "-v", `${this.source}:/source:ro`, "-v", `${join(cargo, "registry")}:/cargo/registry:ro`,
      "-v", `${join(this.work, "target")}:/target`, "-v", `${this.out}:/out`,
      "-e", "CARGO_HOME=/cargo", "-e", "CARGO_TARGET_DIR=/target", "-w", "/source", image(this.repo), ...command,
    ];
    return new Promise((done, fail) => {
      const child = spawn("docker", args, { stdio: ["ignore", "pipe", "pipe"] });
      let text = "";
      const keep = (bytes) => { if (text.length < 200_000) text += bytes; };
      child.stdout.on("data", keep);
      child.stderr.on("data", keep);
      const timer = setTimeout(() => {
        text += `\nstopped after ${LONGEST_S} s`;
        spawn("docker", ["kill", name], { stdio: "ignore" });
      }, LONGEST_S * 1000);
      child.on("error", fail);
      child.on("close", (code) => { clearTimeout(timer); done({ code, text }); });
    });
  }
}
