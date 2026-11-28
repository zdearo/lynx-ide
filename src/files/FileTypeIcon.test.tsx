import { FolderIcon, IconContext } from "@phosphor-icons/react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { FileTypeIcon } from "@/files/FileTypeIcon";

function folderUnder(weight: "fill" | "regular") {
  return renderToStaticMarkup(
    <IconContext.Provider value={{ weight }}>
      <FolderIcon />
    </IconContext.Provider>,
  );
}

function fileTypeUnder(weight: "fill" | "regular") {
  return renderToStaticMarkup(
    <IconContext.Provider value={{ weight }}>
      <FileTypeIcon name="src" isDirectory open={false} />
    </IconContext.Provider>,
  );
}

describe("FileTypeIcon", () => {
  it("keeps its filled glyph whatever the app-wide weight is", () => {
    // The default really changes this glyph, so the second check is not empty.
    expect(folderUnder("regular")).not.toBe(folderUnder("fill"));
    expect(fileTypeUnder("regular")).toBe(fileTypeUnder("fill"));
  });
});
