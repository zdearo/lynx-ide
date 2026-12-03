import { html } from "@codemirror/lang-html";
import {
  Language,
  LanguageSupport,
  StreamLanguage,
  type StreamParser,
} from "@codemirror/language";
import {
  parseMixed,
  Parser,
  type Input,
  type TreeFragment,
} from "@lezer/common";
import { tags } from "@lezer/highlight";

type CodeMode = "echo" | "rawEcho" | "arguments" | "php";
type Mode =
  | CodeMode
  | "markup"
  | "comment"
  | "verbatim"
  | "escapedEcho"
  | "escapedRawEcho";
type LexState = {
  mode: Mode;
  parens: number;
  braces: number;
  quote: "'" | '"' | "`" | null;
  blockComment: boolean;
};
type Stream = Parameters<StreamParser<LexState>["token"]>[0];

const directives = new Set(
  (
    "append auth aware break can canany cannot case checked class component continue csrf dd default disabled dump " +
    "each else elseif elseauth elsecan elsecanany elsecannot elseguest elseisset empty endauth endcan endcanany " +
    "endcannot endcomponent endempty enderror endfor endforeach endforelse endfragment endguest endif endisset " +
    "endonce endphp endprepend endpush endpushonce endprependonce endsection endsession endslot endswitch endunless " +
    "endverbatim endwhile env endenv error extends for foreach forelse fragment guest hasSection if include " +
    "includeFirst includeIf includeUnless includeWhen inject isset js json lang livewire livewireScripts livewireStyles " +
    "method once parent php prepend prependOnce props push pushIf pushOnce readonly required section sectionMissing " +
    "selected session show slot stack style switch unset unless use verbatim vite viteReactRefresh while yield flush stop overwrite"
  ).split(" "),
);

const phpKeywords = new Set(
  "and array as break case catch clone continue default do echo else elseif empty endfor endforeach endif endswitch endwhile fn for foreach function if include include_once instanceof isset list match new or print require require_once return static switch throw try unset use while xor yield".split(
    " ",
  ),
);

function quoted(stream: Stream, state: LexState): string {
  while (!stream.eol()) {
    const char = stream.next();
    if (char === "\\") stream.next();
    else if (char === state.quote) {
      state.quote = null;
      break;
    }
  }
  return "string";
}

function phpBlockComment(stream: Stream, state: LexState): string {
  while (!stream.eol()) {
    if (stream.match("*/")) {
      state.blockComment = false;
      break;
    }
    stream.next();
  }
  return "comment";
}

function codeToken(stream: Stream, state: LexState): string {
  if (state.quote) return quoted(stream, state);
  if (state.blockComment) return phpBlockComment(stream, state);

  if (
    (state.mode === "echo" && state.braces === 0 && stream.match("}}")) ||
    (state.mode === "rawEcho" && state.braces === 0 && stream.match("!!}")) ||
    (state.mode === "php" && stream.match(/^@endphp\b/))
  ) {
    state.mode = "markup";
    return "bladeControl";
  }

  if (stream.eatSpace()) return "bladeCode";
  if (stream.match("//") || stream.match(/^#(?!\[)/)) {
    stream.skipToEnd();
    return "comment";
  }
  if (stream.match("/*")) {
    state.blockComment = true;
    return phpBlockComment(stream, state);
  }

  const char = stream.peek();
  if (char === "'" || char === '"' || char === "`") {
    state.quote = char;
    stream.next();
    return quoted(stream, state);
  }

  if (stream.match(/^\$[a-zA-Z_][\w]*/)) return "variableName";
  if (
    stream.match(
      /^(?:0[xX][a-fA-F\d_]+|0[bB][01_]+|\d[\d_]*(?:\.[\d_]+)?(?:[eE][+-]?[\d_]+)?)/,
    )
  )
    return "number";

  const name = stream.match(/^[a-zA-Z_][\w]*/);
  if (Array.isArray(name)) {
    const word = name[0].toLowerCase();
    if (word === "true" || word === "false") return "bool";
    if (word === "null") return "null";
    if (phpKeywords.has(word)) return "keyword";
    if (stream.match(/^\s*\(/, false)) return "variableName.function";
    return "bladeCode";
  }

  stream.next();
  if (char === "{") state.braces += 1;
  else if (char === "}" && state.braces > 0) state.braces -= 1;
  if (state.mode === "arguments") {
    if (char === "(") state.parens += 1;
    else if (char === ")" && --state.parens === 0) {
      state.mode = "markup";
    }
  }
  return "bladeCode";
}

/** Markup is parsed by real HTML; Blade tokens are omitted from that pass. */
function token(stream: Stream, state: LexState): string {
  switch (state.mode) {
    case "comment":
      if (stream.match("--}}")) state.mode = "markup";
      else if (!stream.match(/^(?:[^-]|-(?!-}}))+/)) stream.next();
      return "bladeComment";
    case "verbatim":
      if (stream.match(/^@endverbatim\b/)) {
        state.mode = "markup";
        return "bladeControl";
      }
      if (!stream.match(/^[^@]+/)) stream.next();
      return "bladeMarkup";
    case "escapedEcho":
    case "escapedRawEcho":
      if (stream.match(state.mode === "escapedEcho" ? "}}" : "!!}"))
        state.mode = "markup";
      else if (!stream.match(/^[^}!]+/)) stream.next();
      return "bladeMarkup";
    case "echo":
    case "rawEcho":
    case "arguments":
    case "php":
      return codeToken(stream, state);
    default:
      break;
  }

  if (stream.match("@{{")) state.mode = "escapedEcho";
  else if (stream.match("@{!!")) state.mode = "escapedRawEcho";
  else if (stream.match("@@")) return "bladeMarkup";
  else if (stream.match("{{--")) {
    state.mode = "comment";
    return "bladeComment";
  } else if (stream.match("{{") || stream.match("{!!")) {
    state.mode = stream.current() === "{{" ? "echo" : "rawEcho";
    state.braces = 0;
    return "bladeControl";
  } else {
    const directive = stream.match(/^@([a-zA-Z_][\w]*)/, false);
    const before = stream.string[stream.pos - 1];
    if (
      Array.isArray(directive) &&
      !/[\w@]/.test(before ?? "") &&
      directives.has(directive[1])
    ) {
      stream.match(directive[0]);
      state.braces = 0;
      if (directive[1] === "verbatim") state.mode = "verbatim";
      else if (stream.match(/^[ \t]*\(/, false)) {
        state.mode = "arguments";
        state.parens = 0;
      } else if (directive[1] === "php") state.mode = "php";
      return "bladeControl";
    }
    if (!stream.match(/^[^@{]+/)) stream.next();
  }
  return "bladeMarkup";
}

const bladeTokens = StreamLanguage.define<LexState>({
  name: "blade",
  languageData: { commentTokens: { block: { open: "{{--", close: "--}}" } } },
  startState: () => ({
    mode: "markup",
    parens: 0,
    braces: 0,
    quote: null,
    blockComment: false,
  }),
  token,
  tokenTable: {
    bladeMarkup: tags.content,
    bladeCode: [],
    bladeControl: tags.controlKeyword,
    bladeComment: tags.blockComment,
  },
});

const markup = html({ selfClosingTags: true, matchClosingTags: false });
const mixMarkup = parseMixed((node) =>
  node.type.isTop
    ? {
        parser: markup.language.parser,
        overlay: (leaf) => leaf.name === "bladeMarkup",
      }
    : null,
);

class BladeParser extends Parser {
  createParse(
    input: Input,
    fragments: readonly TreeFragment[],
    ranges: readonly { from: number; to: number }[],
  ) {
    return mixMarkup(
      bladeTokens.parser.createParse(input, fragments, ranges),
      input,
      fragments,
      ranges,
    );
  }
}

export function blade(): LanguageSupport {
  return new LanguageSupport(
    new Language(bladeTokens.data, new BladeParser(), [], "blade"),
    markup.support,
  );
}
