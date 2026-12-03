// cSpell config for the pre-commit hook.
// The word list, language, and ignored paths live in .vscode/settings.json, so the editor and
// the hook share one list. Add new words there, not here.
const fs = require("fs");
const path = require("path");

const settingsPath = path.join(__dirname, "..", ".vscode", "settings.json");
const raw = fs.readFileSync(settingsPath, "utf8");

// VS Code settings allow // comments and trailing commas; plain JSON doesn't.
const json = raw
  .replace(/^\s*\/\/.*$/gm, "")
  .replace(/,(\s*[\]}])/g, "$1");
const settings = JSON.parse(json);

module.exports = {
  version: "0.2",
  language: settings["cSpell.language"] || "en-US",
  words: settings["cSpell.words"] || [],
  ignorePaths: [
    ".git/**",
    "target/**",
    "**/node_modules/**",
    ...(settings["cSpell.ignorePaths"] || []),
  ],
};
