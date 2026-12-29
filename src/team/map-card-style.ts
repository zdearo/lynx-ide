/** The only outlined surfaces of the app: cards on the map, which float over the dotted canvas. */
export function mapCardStyle(selected: boolean): string {
  return selected
    ? "border border-foreground/45"
    : "border border-foreground/10 transition-[border-color] hover:border-foreground/35";
}
