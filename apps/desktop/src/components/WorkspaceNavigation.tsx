import { FileLock2, History, MessageSquareText } from "lucide-react";

export type Destination = "protect" | "history" | "restore";
const steps = [
  { id: "protect", name: "Pseudonymiser", icon: FileLock2 },
  { id: "history", name: "Documents", icon: History },
  { id: "restore", name: "Restaurer une réponse", icon: MessageSquareText },
] as const;

export function WorkspaceNavigation({ current, onSelect, disabled }: {
  current: Destination;
  onSelect: (destination: Destination) => void;
  disabled: boolean;
}) {
  return <nav className="work-nav" aria-label="Parcours du dossier">
    {steps.map(({ id, name, icon: Icon }) => <button key={id} type="button" disabled={disabled}
      aria-current={current === id ? "page" : undefined} aria-controls={`section-${id}`}
      onClick={() => onSelect(id)}>
      <Icon size={17} aria-hidden="true" />{name}
    </button>)}
  </nav>;
}
