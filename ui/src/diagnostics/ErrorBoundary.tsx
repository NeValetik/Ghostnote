import React from "react";
import { logProblem } from "./diagnosticsApi";
import "./diagnostics.css";

interface Props {
  /** What stops working when this fails, e.g. "Mixer". */
  name: string;
  /** The whole window: the only way out is to load it again. */
  whole?: boolean;
  /** Called in place of showing a message; nothing is left where the part was. */
  onFail?: () => void;
  children: React.ReactNode;
}

const RELOADED = "ghostnote.reloaded";

function reload() {
  try {
    sessionStorage.setItem(RELOADED, "1");
  } catch {
    /* the start then runs as usual */
  }
  window.location.reload();
}

/** Whether the window was loaded again after an error, with the project still open. True once. */
export function wasReloaded(): boolean {
  try {
    const yes = sessionStorage.getItem(RELOADED) !== null;
    sessionStorage.removeItem(RELOADED);
    return yes;
  } catch {
    return false;
  }
}

/** Keeps an error in one part of the window from taking the rest with it. The sound isn't affected either way. */
export class ErrorBoundary extends React.Component<Props, { error: unknown; failed: boolean }> {
  state = { error: null as unknown, failed: false };

  static getDerivedStateFromError(error: unknown) {
    return { error, failed: true };
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo) {
    logProblem(`${this.props.name} failed.`, `${error instanceof Error ? (error.stack ?? error.message) : String(error)}${info.componentStack ?? ""}`);
    this.props.onFail?.();
  }

  render() {
    if (!this.state.failed) return this.props.children;
    const { name, whole, onFail } = this.props;
    if (onFail) return null;
    return (
      <div className={`diag-failed ${whole ? "whole" : ""}`} role="alert">
        <strong>{name} stopped working</strong>
        <p>{whole ? "Your project is still open. Load the window again to go on." : "The rest of Ghostnote goes on. Open it again, and save your project if this keeps happening."}</p>
        <code>{this.state.error instanceof Error ? this.state.error.message : String(this.state.error)}</code>
        <button className="gitreq-btn default" onClick={() => (whole ? reload() : this.setState({ error: null, failed: false }))}>
          {whole ? "Load again" : "Open again"}
        </button>
      </div>
    );
  }
}
