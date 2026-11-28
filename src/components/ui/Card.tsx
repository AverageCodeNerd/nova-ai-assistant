import React from "react";
import "./Card.css";

interface CardProps {
  children: React.ReactNode;
  className?: string;
  onClick?: () => void;
  selected?: boolean;
  padding?: "sm" | "md";
}

export function Card({ children, className = "", onClick, selected, padding = "md" }: CardProps) {
  const clickable = !!onClick;
  return (
    <div
      className={`card card-pad-${padding} ${selected ? "card-selected" : ""} ${clickable ? "card-clickable" : ""} ${className}`}
      onClick={onClick}
      role={clickable ? "button" : undefined}
      tabIndex={clickable ? 0 : undefined}
    >
      {children}
    </div>
  );
}