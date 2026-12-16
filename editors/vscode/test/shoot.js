const path = require("path"), fs = require("fs"), os = require("os");
const { runTests } = require("@vscode/test-electron");
(async () => {
  const root = path.resolve(__dirname, "..");
  const bin = path.resolve(root, "../../target/release/leash");
  const work = fs.mkdtempSync(path.join(os.tmpdir(), "leash-shot-"));
  fs.cpSync(path.join(__dirname, "fixture"), work, { recursive: true });
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "leash-data-"));
  fs.mkdirSync(path.join(data, "User"), { recursive: true });
  fs.writeFileSync(path.join(data, "User", "settings.json"), JSON.stringify({
    "window.newWindowDimensions": "fullscreen", "workbench.colorTheme": "Default Dark Modern",
    "editor.fontSize": 15, "editor.minimap.enabled": false, "workbench.startupEditor": "none",
    "window.commandCenter": false, "workbench.layoutControl.enabled": false, "chat.commandCenter.enabled": false,
    "workbench.secondarySideBar.defaultVisibility": "hidden", "chat.disableAIFeatures": true, "editor.stickyScroll.enabled": false,
  }));
  await runTests({
    extensionDevelopmentPath: root, extensionTestsPath: path.join(__dirname, process.env.LEASH_SHOT_SCRIPT || "shot.js"),
    launchArgs: [work, "--disable-extensions", "--disable-workspace-trust", "--skip-welcome", `--user-data-dir=${data}`],
    extensionTestsEnv: { PATH: `${path.dirname(bin)}:${process.env.PATH}`, LEASH_SHOT: process.env.LEASH_SHOT, LEASH_SHOT_VIEW: process.env.LEASH_SHOT_VIEW, LEASH_SHOT_JOURNAL: process.env.LEASH_SHOT_JOURNAL },
  });
})().catch((e) => { console.error(e); process.exit(1); });
