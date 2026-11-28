export type ProposalStatusWire =
  | "proposed"
  | "approved"
  | "rejected"
  | "applied"
  | "rolled_back";

export interface ImprovementProposalWire {
  id: string;
  title: string;
  rationale: string;
  target: string;
  proposed_value: number;
  current_value: number | null;
  status: ProposalStatusWire;
  snapshot_before: string | null;
  snapshot_after: string | null;
  created_at: string;
  reviewed_at: string | null;
  applied_at: string | null;
  rolled_back_at: string | null;
}

export interface ImprovementMetricWire {
  name: string;
  value: number;
}

export interface ImprovementStatusWire {
  total: number;
  proposed: number;
  approved: number;
  applied: number;
}

export function isImprovementEventKind(kind: string): boolean {
  return kind === "improvement" || kind.startsWith("improvement.");
}

export function proposalStatusLabel(status: ProposalStatusWire): string {
  switch (status) {
    case "proposed":
      return "Proposed";
    case "approved":
      return "Approved";
    case "rejected":
      return "Rejected";
    case "applied":
      return "Applied";
    case "rolled_back":
      return "Rolled back";
    default:
      return "Unknown";
  }
}

export function proposalTone(status: ProposalStatusWire): "neutral" | "accent" | "warning" | "error" | "success" {
  switch (status) {
    case "approved":
    case "applied":
      return "success";
    case "rejected":
      return "error";
    case "rolled_back":
      return "warning";
    default:
      return "accent";
  }
}

export function targetLabel(target: string): string {
  return target
    .split(".")
    .map((part) => part.replace(/_/g, " "))
    .join(" · ");
}

export function proposalSummary(proposal: ImprovementProposalWire): string {
  const from = proposal.current_value ?? 0;
  return `${targetLabel(proposal.target)} · ${from} → ${proposal.proposed_value}`;
}

export function metricLabel(name: string): string {
  return name
    .split("_")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(" ");
}
