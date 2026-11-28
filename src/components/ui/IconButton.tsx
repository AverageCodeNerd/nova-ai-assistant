import React from "react";
import "./IconButton.css";

interface IconButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  icon: React.ReactNode;
  label?: string;
  active?: boolean;
}

export function IconButton({ icon, label, active, className = "", ...rest }: IconButtonProps) {
  return (
    <button
      className={`icon-btn ${active ? "icon-btn-active" : ""} ${className}`}
      aria-label={label}
      title={label}
      {...rest}
    >
      {icon}
    </button>
  );
}