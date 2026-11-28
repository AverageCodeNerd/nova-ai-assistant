import React from "react";
import "./Badge.css";

export type BadgeTone = "neutral" | "accent" | "warning" | "error" | "success";

interface BadgeProps {
  tone?: BadgeTone;
  children: React.ReactNode;
  className?: string;
}

export function Badge({ tone = "neutral", children, className = "" }: BadgeProps) {
  return <span className={`badge badge-${tone} ${className}`}>{children}</span>;
}