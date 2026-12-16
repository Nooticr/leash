// Downloads VS Code, starts it with this extension and a folder holding a
// Leash program, and runs suite.js inside it. `leash` must be built at
// target/release/leash, or named by LEASH_BIN.
const path = require("path");
const fs = require("fs");
const os = require("os");
const { runTests } = require("@vscode/test-electron");

async function main() {
  const here = path.resolve(__dirname, "..");
  // LEASH_EXTENSION: a folder holding the extension as packaged (the
  // `extension/` of a .vsix, unzipped), to test what is shipped.
  const root = process.env.LEASH_EXTENSION ? path.resolve(process.env.LEASH_EXTENSION) : here;
  const bin = process.env.LEASH_BIN || path.resolve(here, "../../target/release/leash");
  if (!fs.existsSync(bin)) throw new Error(`no leash at ${bin}: build it, or set LEASH_BIN`);
  const work = fs.mkdtempSync(path.join(os.tmpdir(), "leash-vscode-"));
  fs.cpSync(path.join(__dirname, "fixture"), work, { recursive: true });
  // VS Code's own data in a short path of its own: the socket it opens
  // there must fit in 107 characters, which a deep checkout does not.
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "leash-data-"));
  const args = [work, "--disable-extensions", "--disable-workspace-trust", "--skip-welcome", `--user-data-dir=${data}`];
  // With leash on the PATH: the analyzer answers.
  await runTests({
    extensionDevelopmentPath: root,
    extensionTestsPath: path.join(__dirname, "suite.js"),
    launchArgs: args,
    extensionTestsEnv: { PATH: `${path.dirname(bin)}${path.delimiter}${process.env.PATH}` },
  });
  // With no leash anywhere: colours still load, and nothing breaks.
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "leash-home-"));
  await runTests({
    extensionDevelopmentPath: root,
    extensionTestsPath: path.join(__dirname, "missing.js"),
    launchArgs: args,
    extensionTestsEnv: { PATH: "/usr/bin:/bin", HOME: home, LEASH_HOME: path.join(home, ".leash") },
  });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
