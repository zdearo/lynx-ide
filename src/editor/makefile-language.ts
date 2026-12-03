import { StreamLanguage } from "@codemirror/language";

/** Lightweight syntax for targets, recipes and variables; it never runs Make. */
export function makefile() {
  return StreamLanguage.define({
    name: "makefile",
    languageData: { commentTokens: { line: "#" } },
    token(stream) {
      if (stream.eatSpace()) return null;
      if (stream.match(/^#.*/)) return "lineComment";
      if (stream.match(/^\$\([^)]*\)|^\$\{[^}]*\}|^\$[@%<?^+*|]/))
        return "variableName";
      if (
        stream.match(
          /^(?:include|-include|sinclude|ifeq|ifneq|ifdef|ifndef|else|endif|define|endef|export|unexport|override|private|vpath)(?=\s|$)/,
        )
      )
        return "keyword";
      if (stream.match(/^[^\s:=#$]+(?=\s*(?:::=|::=|:=|\+=|\?=|!=|=))/))
        return "variableName";
      if (stream.match(/^[^\s:=#$]+(?=\s*:(?![=:]))/)) return "labelName";
      if (stream.match(/^(?:::=|::=|:=|\+=|\?=|!=|=|::?)/)) return "operator";
      if (stream.match(/^"(?:\\.|[^"\\])*"|^'[^']*'/)) return "string";
      if (!stream.eatWhile(/[^\s:$=#"'!?+]/)) stream.next();
      return null;
    },
  });
}
