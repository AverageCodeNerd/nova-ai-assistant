import React from "react";
import "./Input.css";

interface InputProps extends React.InputHTMLAttributes<HTMLInputElement> {
  label?: string;
}

export function Input({ label, className = "", ...rest }: InputProps) {
  return (
    <div className="field">
      {label && <label className="field-label">{label}</label>}
      <input className={`input ${className}`} {...rest} />
    </div>
  );
}