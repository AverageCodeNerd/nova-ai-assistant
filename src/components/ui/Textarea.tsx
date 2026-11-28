import React from "react";
import "./Input.css";

interface TextareaProps extends React.TextareaHTMLAttributes<HTMLTextAreaElement> {
  label?: string;
}

export function Textarea({ label, className = "", ...rest }: TextareaProps) {
  return (
    <div className="field">
      {label && <label className="field-label">{label}</label>}
      <textarea className={`textarea ${className}`} {...rest} />
    </div>
  );
}