import { Component, type ReactNode } from "react";
import { report } from "./app";
import { t } from "./language";

/** Keeps an error in one panel from taking down the window, and unsaved work with it. */
export class Guard extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: Error) {
    report({ kind: "Error", text: error.message, source: t("Altidumb") });
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <p className="empty">
        {t("This could not be shown.")}
        <button onClick={() => this.setState({ failed: false })}>{t("Try Again")}</button>
      </p>
    );
  }
}
