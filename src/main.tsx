import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { applyAppIcon, currentAppIcon, DEFAULT_APP_ICON } from "./services/appIcon";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/app.css";

// The default icon is built into the app; only another choice needs applying.
if (currentAppIcon() !== DEFAULT_APP_ICON) void applyAppIcon();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);