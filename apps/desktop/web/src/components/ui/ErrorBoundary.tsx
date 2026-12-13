import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertTriangle, RotateCcw } from "lucide-react";

interface ErrorBoundaryProps {
  title: string;
  reloadLabel: string;
  onReset?: () => void;
  children: ReactNode;
}

interface ErrorBoundaryState {
  error: Error | null;
}

export class ErrorBoundary extends Component<
  ErrorBoundaryProps,
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error("[GoForLinux ErrorBoundary]", error, info.componentStack);
  }

  private handleRecover = () => {
    this.setState({ error: null });
    this.props.onReset?.();
  };

  render(): ReactNode {
    if (!this.state.error) {
      return this.props.children;
    }

    return (
      <div
        role="alert"
        className="h-dvh w-full bg-surface-1 text-zinc-100 flex items-center justify-center p-6"
      >
        <div className="max-w-md w-full rounded-xl bg-surface-elevated border border-rose-500/40 p-5 space-y-3 shadow-2xl">
          <div className="flex items-center gap-2 text-rose-300 font-semibold text-sm">
            <AlertTriangle className="w-4 h-4 shrink-0" />
            <span>{this.props.title}</span>
          </div>
          <pre className="rounded-md bg-surface-3 border border-white/[0.08] p-3 text-xs font-mono text-zinc-300 whitespace-pre-wrap break-words max-h-40 overflow-auto">
            {this.state.error.message}
          </pre>
          <div className="flex justify-end">
            <button
              type="button"
              onClick={this.handleRecover}
              className="h-8 px-3.5 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold text-xs inline-flex items-center gap-1.5 transition cursor-pointer"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span>{this.props.reloadLabel}</span>
            </button>
          </div>
        </div>
      </div>
    );
  }
}
