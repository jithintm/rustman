import { Component, type ReactNode } from "react";
import { Alert } from "@/components/arc/alert/alert";
import { Button } from "@/components/arc/button/button";
import { closeAllTabs } from "@/store";

/** Without this, one bad value in a restored tab would leave an empty window at every launch. */
export class Crash extends Component<{ children: ReactNode }, { error: unknown }> {
  state = { error: null as unknown };
  static getDerivedStateFromError(error: unknown) { return { error }; }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="boot" data-tauri-drag-region>
        <Alert tone="danger" title="Something went wrong">
          <span className="selectable" style={{ display: "block", marginBottom: 8 }}>{String(this.state.error)}</span>
          <Button size="sm" variant="secondary" onClick={() => this.setState({ error: null })}>Try again</Button>{" "}
          <Button size="sm" variant="secondary" onClick={() => { closeAllTabs(); this.setState({ error: null }); }}>Close all tabs</Button>
        </Alert>
      </div>
    );
  }
}
