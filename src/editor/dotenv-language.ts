import { StreamLanguage } from "@codemirror/language";

export function dotenv() {
  return StreamLanguage.define<{ quote: string }>({
    name: "dotenv",
    languageData: { commentTokens: { line: "#" } },
    startState: () => ({ quote: "" }),
    token(stream, state) {
      if (state.quote || stream.match(/["']/)) {
        state.quote ||= stream.current();
        while (!stream.eol()) {
          const char = stream.next();
          if (char === "\\" && state.quote === '"') stream.next();
          else if (char === state.quote) {
            state.quote = "";
            break;
          }
        }
        return "string";
      }
      if (stream.eatSpace()) return null;
      if (stream.match(/^#.*/)) return "lineComment";
      if (stream.match(/^export(?=\s)/)) return "keyword";
      if (stream.match(/^[\w.-]+(?=\s*=)/)) return "propertyName";
      if (stream.match(/^\$\{[^}]*\}|^\$[a-z_]\w*/i)) return "variableName";
      if (stream.eat("=")) return "operator";
      if (!stream.eatWhile(/[^\s="'$#]/)) stream.next();
      return "string";
    },
  });
}
