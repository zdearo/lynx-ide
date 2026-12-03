import { EditorState } from "@codemirror/state";
import { ensureSyntaxTree } from "@codemirror/language";
import { highlightTree, tagHighlighter, tags } from "@lezer/highlight";
import { describe, expect, it } from "vitest";

import { blade } from "@/editor/blade-language";

const style = tagHighlighter([
  { tag: tags.tagName, class: "html-tag" },
  { tag: tags.attributeName, class: "html-attribute" },
  { tag: tags.controlKeyword, class: "directive" },
  { tag: tags.keyword, class: "keyword" },
  { tag: tags.blockComment, class: "comment" },
  { tag: tags.string, class: "string" },
  { tag: tags.variableName, class: "variable" },
  { tag: tags.number, class: "number" },
]);

function highlighted(state: EditorState) {
  const tree = ensureSyntaxTree(state, state.doc.length, 5000);
  if (!tree) throw new Error("Blade syntax tree did not finish");
  const pieces: [string, string][] = [];
  highlightTree(tree, style, (from, to, cls) => {
    pieces.push([state.sliceDoc(from, to), cls]);
  });
  return pieces;
}

function makeState(doc: string) {
  return EditorState.create({ doc, extensions: [blade()] });
}

describe("Blade templates", () => {
  it("mixes real HTML components with directives, comments and both echoes", () => {
    const pieces = highlighted(
      makeState(`<x-layout title="{{ $title }}">
{{-- Keep {{ $neverShown }}
     and @else unparsed here. --}}
@foreach ($users as $user)
  <a href="/users/{{ $user->id }}">{{ $user->name }}</a>
  {!! $message !!}
@endforeach
<x-footer />
</x-layout>`),
    );

    expect(pieces).toEqual(
      expect.arrayContaining([
        ["x-layout", "html-tag"],
        ["x-footer", "html-tag"],
        ["title", "html-attribute"],
        ["href", "html-attribute"],
        ["@foreach", "directive"],
        ["$users", "variable"],
        ["@endforeach", "directive"],
        ["{{", "directive"],
        ["}}", "directive"],
        ["{!!", "directive"],
        ["!!}", "directive"],
        ["$message", "variable"],
      ]),
    );
    expect(pieces).not.toContainEqual(["@else", "directive"]);
    expect(pieces).not.toContainEqual(["$neverShown", "variable"]);
    expect(
      pieces.some(([part, cls]) => part.includes("@else") && cls === "comment"),
    ).toBe(true);
  });

  it("leaves client expressions, escaped directives, emails and verbatim text alone", () => {
    const pieces = highlighted(
      makeState(`<p>@@if example@if.test literal@else</p>
@{{ $clientValue }}
@{!! $clientHtml !!}
@verbatim
  <i>{{ $clientOnly }}</i>
  @if($clientCondition)
@endverbatim
@if ($server)
  <strong>{{ $name }}</strong>
@endif`),
    );
    expect(
      pieces.filter(([, cls]) => cls === "directive").map(([part]) => part),
    ).toEqual(["@verbatim", "@endverbatim", "@if", "{{", "}}", "@endif"]);
    expect(
      pieces.filter(([, cls]) => cls === "variable").map(([part]) => part),
    ).toEqual(["$server", "$name"]);
    expect(pieces).toContainEqual(["i", "html-tag"]);
  });

  it("honors nested arguments, quoted closing markers and multiline PHP blocks", () => {
    const pieces = highlighted(
      makeState(`@if (in_array(')', $values) && count($values) > 1)
  {{ str_replace("}}", "!',", $name) }}
  {!! "!!}" . $markup !!}
  @php
    $quantity = /* @endphp
                    not the end */ 42;
  @endphp
  <output>{{ $quantity }}</output>
@endif`),
    );
    expect(pieces).toEqual(
      expect.arrayContaining([
        ["')'", "string"],
        ['"}}"', "string"],
        ['"!!}"', "string"],
        ["42", "number"],
        ["@endphp", "directive"],
        ["output", "html-tag"],
        ["@endif", "directive"],
      ]),
    );
    expect(
      pieces.filter(([part, cls]) => part === "@endphp" && cls === "directive"),
    ).toHaveLength(1);
  });

  it("keeps embedded HTML CSS and JavaScript syntax", () => {
    const pieces = highlighted(
      makeState(`<style>@media (min-width: 640px) { .shell { width: 690px; } }</style>
<script>const message = 'ready';</script>
<button @click="open">{{ $title }}</button>`),
    );
    expect(pieces).toEqual(
      expect.arrayContaining([
        ["style", "html-tag"],
        ["script", "html-tag"],
        ["const", "keyword"],
        ["'ready'", "string"],
        ["@click", "html-attribute"],
        ["{{", "directive"],
      ]),
    );
    expect(pieces).not.toContainEqual(["@media", "directive"]);
  });

  it("recovers HTML highlighting after editing an incomplete comment", () => {
    const prefix = "<p>Unchanged before</p>\n".repeat(200);
    const comment = "{{-- incomplete";
    const state = makeState(prefix + comment + "\n<h2>{{ $message }}</h2>");
    expect(highlighted(state)).not.toContainEqual(["h2", "html-tag"]);
    const repaired = state.update({
      changes: { from: prefix.length + comment.length, insert: " --}}" },
    }).state;
    const pieces = highlighted(repaired);
    expect(pieces).toEqual(highlighted(makeState(repaired.doc.toString())));
    expect(pieces).toEqual(
      expect.arrayContaining([
        ["h2", "html-tag"],
        ["$message", "variable"],
      ]),
    );
  });
});
