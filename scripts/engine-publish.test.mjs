import { createHash } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  pendingUploads,
  plan,
  signFile,
  readManifest,
  uploadArgs,
  verifyArchive,
} from "./engine-publish.mjs";

const ARCHIVE = "lynx-browser-engine-linux-x64-154.0.34-p2.tar.gz";
const MANIFEST = "browser-engine-manifest-linux-x64-p2.json";
const CONTENT = "engine bytes";

let packageDir;

function manifestFor(archive = ARCHIVE, overrides = {}) {
  return {
    version: "154.0.34-p2",
    protocol: 2,
    platform: "linux-x64",
    cef: "154.0.34",
    archive,
    sha256: createHash("sha256").update(CONTENT).digest("hex"),
    size: Buffer.byteLength(CONTENT),
    ...overrides,
  };
}

function writePackage(manifest, files = { [ARCHIVE]: CONTENT }) {
  for (const [name, content] of Object.entries(files)) {
    writeFileSync(join(packageDir, name), content);
  }
  writeFileSync(join(packageDir, MANIFEST), JSON.stringify(manifest));
}

beforeEach(() => {
  packageDir = mkdtempSync(join(tmpdir(), "lynx-engine-"));
});

afterEach(() => {
  rmSync(packageDir, { recursive: true, force: true });
});

describe("readManifest", () => {
  it("reads the one manifest in the package", () => {
    writePackage(manifestFor());
    const { file, manifest } = readManifest(packageDir);
    expect(file).toBe(MANIFEST);
    expect(manifest.version).toBe("154.0.34-p2");
    expect(manifest.archive).toBe(ARCHIVE);
  });

  it("refuses a package without a manifest, or with two", () => {
    expect(() => readManifest(packageDir)).toThrow(/found 0/);
    writePackage(manifestFor());
    writeFileSync(
      join(packageDir, "browser-engine-manifest-windows-x64-p2.json"),
      "{}",
    );
    expect(() => readManifest(packageDir)).toThrow(/found 2/);
  });

  it("refuses to publish a protocol through another protocol's manifest", () => {
    writePackage(manifestFor(ARCHIVE, { protocol: 4 }));
    expect(() => readManifest(packageDir)).toThrow(/platform and protocol/);
  });

  it("refuses an archive name that is not a plain file name", () => {
    writePackage(manifestFor("../escape.tar.gz"));
    expect(() => readManifest(packageDir)).toThrow(/not a plain file name/);
  });
});

describe("verifyArchive", () => {
  it("accepts the archive the manifest describes", async () => {
    writePackage(manifestFor());
    await expect(
      verifyArchive(packageDir, manifestFor()),
    ).resolves.toBeUndefined();
  });

  it("refuses an archive whose bytes changed, even at the same size", async () => {
    writePackage(manifestFor(), { [ARCHIVE]: "ENGINE BYTES" });
    await expect(verifyArchive(packageDir, manifestFor())).rejects.toThrow(
      /does not match its checksum/,
    );
  });

  it("refuses an archive of the wrong size", async () => {
    writePackage(manifestFor(), { [ARCHIVE]: CONTENT + "!" });
    await expect(verifyArchive(packageDir, manifestFor())).rejects.toThrow(
      /bytes, the manifest says/,
    );
  });
});

describe("plan", () => {
  it("points the pointer at the archive inside the version's folder", () => {
    const { pointer } = plan(manifestFor(), MANIFEST);
    expect(pointer.archive).toBe(`154.0.34-p2/${ARCHIVE}`);
    expect(pointer.sha256).toBe(manifestFor().sha256);
    expect(pointer.version).toBe("154.0.34-p2");
  });

  it("uploads the archive, the version's manifest, the signature, and the pointer last", () => {
    const { uploads } = plan(manifestFor(), MANIFEST);
    expect(uploads.map((entry) => entry.key)).toEqual([
      `engine/154.0.34-p2/${ARCHIVE}`,
      `engine/154.0.34-p2/${MANIFEST}`,
      `engine/${MANIFEST}.sig`,
      `engine/${MANIFEST}`,
    ]);
    expect(uploads[2].from).toBe("out");
    expect(uploads[3].from).toBe("out");
  });
});

describe("uploadArgs", () => {
  it("puts a package file in the bucket from an absolute path", () => {
    const [entry] = plan(manifestFor(), MANIFEST).uploads;
    const args = uploadArgs(entry, "engine-package", "engine-out");
    expect(args.slice(0, 4)).toEqual([
      "r2",
      "object",
      "put",
      `lynx-releases-prod/engine/154.0.34-p2/${ARCHIVE}`,
    ]);
    const file = args[args.indexOf("--file") + 1];
    expect(isAbsolute(file)).toBe(true);
    expect(file.endsWith(join("engine-package", ARCHIVE))).toBe(true);
    expect(args).toContain("--remote");
  });

  it("takes the pointer from the output folder, not the package", () => {
    const pointer = plan(manifestFor(), MANIFEST).uploads[3];
    const args = uploadArgs(pointer, "engine-package", "engine-out");
    const file = args[args.indexOf("--file") + 1];
    expect(file.endsWith(join("engine-out", MANIFEST))).toBe(true);
  });
});

describe("pendingUploads", () => {
  it("sends everything for a version that is new", () => {
    const { uploads } = plan(manifestFor(), MANIFEST);
    expect(pendingUploads(uploads, ARCHIVE, false)).toEqual(uploads);
  });

  it("keeps the archive of a published version and still moves the pointer", () => {
    const { uploads } = plan(manifestFor(), MANIFEST);
    const pending = pendingUploads(uploads, ARCHIVE, true);
    expect(pending.map((entry) => entry.key)).toEqual([
      `engine/154.0.34-p2/${MANIFEST}`,
      `engine/${MANIFEST}.sig`,
      `engine/${MANIFEST}`,
    ]);
    expect(pending[2].from).toBe("out");
  });
});

describe("signFile", () => {
  it("refuses to sign without the key, so nothing unsigned is published", () => {
    expect(() => signFile("pointer.json", {})).toThrow(
      /TAURI_SIGNING_PRIVATE_KEY is not set/,
    );
  });
});
