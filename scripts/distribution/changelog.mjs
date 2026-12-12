import { readFileSync } from "node:fs";

const labels = {
  pt: ["Novidades", "Melhorias", "Correções"],
  en: ["Added", "Improved", "Fixed"],
};

export function parseChangelog(source) {
  const entries = {};
  let entry, translation, language, items;
  const lines = source.trim().split(/\r?\n/);
  if (lines.shift() !== "# Changelog") throw Error("Expected # Changelog");
  for (const [index, raw] of lines.entries()) {
    const line = raw.trim();
    if (!line) continue;
    const fail = () => {
      throw Error(
        "Invalid or duplicate CHANGELOG.md line " + (index + 2) + ": " + line,
      );
    };
    const version = line.match(/^## (\d+\.\d+\.\d+)$/)?.[1];
    const locale = line.match(/^### (pt|en)$/)?.[1];
    if (version) {
      if (entries[version]) fail();
      entry = entries[version] = {};
      translation = null;
    } else if (locale && entry) {
      if (entry[locale]) fail();
      language = locale;
      translation = entry[locale] = { title: "", sections: [], media: [] };
      items = null;
    } else if (!translation || /<\/?[a-z]/i.test(line)) {
      fail();
    } else if (!translation.title && !/^[#!-]/.test(line)) {
      translation.title = line;
    } else if (line.startsWith("#### ")) {
      const label = line.slice(5);
      if (
        !labels[language].includes(label) ||
        translation.sections.some((s) => s.label === label)
      )
        fail();
      items = [];
      translation.sections.push({ label, items });
    } else if (items && line.startsWith("- ")) {
      items.push(line.slice(2));
    } else {
      const asset = line.match(
        /^!\[([^\]]+)\]\(docs\/(assets\/[\w/-]+\.(?:png|jpg|webp|gif|mp4|webm))\)$/,
      );
      if (!asset) fail();
      translation.media.push({ alt: asset[1], path: asset[2] });
    }
  }
  if (!entry) throw Error("Empty CHANGELOG.md");
  for (const [version, release] of Object.entries(entries)) {
    for (const lang of ["pt", "en"]) {
      const text = release[lang];
      if (
        !text?.title ||
        !text.sections.length ||
        text.sections.some((s) => !s.items.length)
      )
        throw Error("Incomplete changelog for " + version + " (" + lang + ")");
    }
  }
  return entries;
}

export function readChangelog() {
  return parseChangelog(
    readFileSync(new URL("../../CHANGELOG.md", import.meta.url), "utf8"),
  );
}

export function releaseNotes(version, entries = readChangelog()) {
  const text = entries[version]?.en;
  if (!text) throw Error("Missing CHANGELOG.md entry for " + version);
  return [
    text.title,
    ...text.sections.map(
      ({ label, items }) =>
        label + "\n" + items.map((item) => "• " + item).join("\n"),
    ),
  ].join("\n\n");
}
