export type GlobalShortcut = "send" | "search" | "console" | "save";

export function globalShortcutFor(
  event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey">,
  modalOpen: boolean,
): GlobalShortcut | null {
  if (modalOpen || (!event.metaKey && !event.ctrlKey)) return null;
  if (event.key === "Enter") return "send";
  switch (event.key.toLowerCase()) {
    case "k":
      return "search";
    case "`":
      return "console";
    case "s":
      return "save";
    default:
      return null;
  }
}
