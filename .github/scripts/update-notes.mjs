import process from "node:process";
import { appendFileSync, readFileSync } from "node:fs";
import { randomUUID } from "node:crypto";

// Release Please writes the newest version first. The updater displays plain text.
const changelog = readFileSync("CHANGELOG.md", "utf8");
const notes = (changelog.split(/^## /m)[1] ?? "")
  .split("\n")
  .slice(1)
  .map((line) =>
    line
      .replace(/^### /, "")
      .replace(/^\* /, "• ")
      .replaceAll("**", "")
      .replace(/\(\[[0-9a-f]+\]\([^)]+\)\)/gi, "")
      .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
      .trimEnd(),
  )
  .join("\n")
  .trim();
const delimiter = randomUUID();
appendFileSync(process.env.GITHUB_OUTPUT, `notes<<${delimiter}\n${notes}\n${delimiter}\n`);
