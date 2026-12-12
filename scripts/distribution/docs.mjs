import { readChangelog } from "./changelog.mjs";
import { readFileSync, writeFileSync, mkdirSync, readdirSync } from "node:fs";
import { resolve, dirname, posix } from "node:path";
import { fileURLToPath } from "node:url";
import MarkdownIt from "markdown-it";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../docs");
const output = resolve(process.argv[2] || "dist/docs");
const version = process.argv[3] || "latest";
if (!/^(latest|v\d+\.\d+\.\d+)$/.test(version))
  throw Error("Invalid docs version");
const md = new MarkdownIt();
const sections = [
  "getting-started",
  "workspace",
  "agents",
  "bots",
  "remote",
  "settings",
];
const guides = {};
const links = [];
const assets = new Set();
for (const locale of ["pt", "en"]) {
  const pages = [];
  for (const file of readdirSync(resolve(root, locale), {
    recursive: true,
  }).filter((f) => f.endsWith(".md"))) {
    const slug = file.replaceAll("\\", "/").slice(0, -3);
    const section = slug.split("/")[0];
    if (!sections.includes(section) || !/^[-a-z0-9]+\/[-a-z0-9]+$/.test(slug))
      throw Error(file);
    const source = readFileSync(resolve(root, locale, file), "utf8").replaceAll(
      "\r\n",
      "\n",
    );
    const match = source.match(/^---\n([\s\S]*?)\n---\n+([\s\S]*)$/);
    if (!match) throw Error(file);
    const { title, description, order, icon } = Bun.YAML.parse(match[1]);
    const markdown = match[2];
    if (
      ![title, description, icon].every(
        (v) => typeof v === "string" && v.trim(),
      ) ||
      !Number.isSafeInteger(order) ||
      !markdown.startsWith("# ")
    )
      throw Error(file);
    const headings = [];
    const tokens = md.parse(markdown, {});
    for (const [i, token] of tokens.entries()) {
      if (token.type === "heading_open" && token.tag !== "h1") {
        const text = tokens[i + 1].content;
        const id = text
          .toLowerCase()
          .normalize("NFD")
          .replace(/\p{M}|[^\p{L}\d\s-]/gu, "")
          .trim()
          .replace(/\s+/g, "-");
        if (!id || headings.some((h) => h.id === id))
          throw Error("Duplicate heading " + file + " " + id);
        headings.push({ id, text, level: Number(token.tag[1]) });
      }
      for (const child of token.children || []) {
        const href = child.attrGet("href") || child.attrGet("src");
        if (!href || /^https:\/\//.test(href)) continue;
        const [path, anchor] = href.split("#");
        if (child.type === "image") {
          const asset = posix.join(locale, posix.dirname(slug), path);
          if (!/^assets\/[a-zA-Z0-9/_-]+\.(png|jpg|webp|gif)$/.test(asset))
            throw Error(href);
          assets.add(asset);
        } else {
          if (path && !path.endsWith(".md")) throw Error(href);
          links.push({
            locale,
            slug,
            target: path
              ? posix.join(posix.dirname(slug), path.slice(0, -3))
              : slug,
            anchor,
          });
        }
      }
    }
    pages.push({
      slug,
      title,
      description,
      order,
      icon,
      section,
      markdown,
      headings,
      search: tokens
        .filter((t) => t.type === "inline")
        .map((t) => t.content)
        .join(" "),
    });
  }
  guides[locale] = pages.sort(
    (a, b) =>
      sections.indexOf(a.section) - sections.indexOf(b.section) ||
      a.order - b.order ||
      a.slug.localeCompare(b.slug),
  );
}
if (
  !guides.pt.length ||
  guides.pt.map((p) => p.slug).join() !== guides.en.map((p) => p.slug).join()
)
  throw Error("Translation mismatch");
for (const { locale, slug, target, anchor } of links) {
  const page = guides[locale].find((p) => p.slug === target);
  if (!page || (anchor && !page.headings.some((h) => h.id === anchor)))
    throw Error(
      "Broken link " + locale + "/" + slug + " -> " + target + "#" + anchor,
    );
}
mkdirSync(output, { recursive: true });
if (version === "latest") {
  const changelog = readChangelog();
  for (const release of Object.values(changelog)) {
    for (const translation of Object.values(release)) {
      for (const media of translation.media) assets.add(media.path);
    }
  }
  writeFileSync(resolve(output, "changelog.json"), JSON.stringify(changelog));
}
for (const asset of assets) {
  mkdirSync(dirname(resolve(output, version, asset)), { recursive: true });
  writeFileSync(
    resolve(output, version, asset),
    readFileSync(resolve(root, asset)),
  );
}
writeFileSync(
  resolve(output, version + ".json"),
  JSON.stringify({
    version,
    revision: process.env.GITHUB_SHA || "main",
    guides,
  }),
);
console.log(
  guides.pt.length + " bilingual guides, " + links.length + " internal links",
);
