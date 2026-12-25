"use client";

import React, { useState } from "react";
import type { Message } from "ai/react";
import {
  ChevronDown,
  ChevronRight,
  Send,
  Sparkles,
  Wrench,
  CheckCircle2,
  XCircle,
  AlertTriangle,
} from "lucide-react";

interface ChatPanelProps {
  messages: Message[];
  input: string;
  handleInputChange: (e: React.ChangeEvent<HTMLInputElement>) => void;
  handleSubmit: (e: React.FormEvent<HTMLFormElement>) => void;
  isLoading: boolean;
  onQuickReply: (text: string) => void;
  error?: Error;
}

interface ToolTraceResult {
  tool?: string;
  latencyMs?: number;
  isError?: boolean;
  data?: Record<string, unknown>;
}

function ToolInvocationCard({
  toolName,
  args,
  result,
  state,
}: {
  toolName: string;
  args: unknown;
  result?: ToolTraceResult;
  state: string;
}) {
  const [open, setOpen] = useState(false);
  const isErr = Boolean(result?.isError);
  const latency = result?.latencyMs;

  return (
    <div className="my-1.5 rounded-lg border border-slate-700/80 bg-slate-900/70 text-xs">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex w-full items-center justify-between px-3 py-2 text-left hover:bg-slate-800/50 rounded-lg transition-colors"
      >
        <div className="flex items-center gap-2">
          {open ? (
            <ChevronDown className="h-3.5 w-3.5 text-slate-400" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 text-slate-400" />
          )}
          <Wrench className="h-3.5 w-3.5 text-orange-400" />
          <span className="font-mono font-semibold text-slate-200">
            {toolName}
          </span>
          {state !== "result" ? (
            <span className="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] text-amber-300">
              running...
            </span>
          ) : isErr ? (
            <span className="flex items-center gap-1 rounded bg-red-500/20 px-1.5 py-0.5 text-[10px] text-red-300">
              <XCircle className="h-3 w-3" /> blocked
            </span>
          ) : (
            <span className="flex items-center gap-1 rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] text-emerald-300">
              <CheckCircle2 className="h-3 w-3" /> ok
            </span>
          )}
        </div>
        {typeof latency === "number" && (
          <span className="font-mono text-[11px] text-slate-400">
            {latency} ms
          </span>
        )}
      </button>

      {open && (
        <div className="border-t border-slate-800 px-3 py-2 space-y-2 font-mono text-[11px] overflow-x-auto">
          <div>
            <div className="text-slate-400 mb-0.5">Input:</div>
            <pre className="text-slate-300 whitespace-pre-wrap break-all">
              {JSON.stringify(args ?? {}, null, 2)}
            </pre>
          </div>
          {result !== undefined && (
            <div>
              <div className="text-slate-400 mb-0.5">Output:</div>
              <pre className="text-slate-300 whitespace-pre-wrap break-all max-h-60 overflow-y-auto">
                {JSON.stringify(result.data ?? result, null, 2)}
              </pre>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function renderInlineMarkdown(text: string): React.ReactNode[] {
  const parts = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return parts.map((part, idx) => {
    if (part.startsWith("**") && part.endsWith("**") && part.length > 4) {
      return (
        <strong key={idx} className="font-semibold text-white">
          {part.slice(2, -2)}
        </strong>
      );
    }
    if (part.startsWith("`") && part.endsWith("`") && part.length > 2) {
      return (
        <code
          key={idx}
          className="rounded bg-slate-900/90 px-1.5 py-0.5 text-xs text-orange-300"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    return <React.Fragment key={idx}>{part}</React.Fragment>;
  });
}

function FormattedMessage({ content }: { content: string }) {
  const lines = content.split("\n");
  return (
    <div className="space-y-1">
      {lines.map((line, i) => {
        const trimmed = line.trim();
        if (!trimmed) {
          return <div key={i} className="h-1" />;
        }
        const bulletMatch = trimmed.match(/^[-*]\s+(.*)$/);
        if (bulletMatch) {
          return (
            <div key={i} className="flex items-start gap-2 pl-1">
              <span className="text-orange-400 select-none">•</span>
              <span className="flex-1">{renderInlineMarkdown(bulletMatch[1])}</span>
            </div>
          );
        }
        return <div key={i}>{renderInlineMarkdown(line)}</div>;
      })}
    </div>
  );
}

export default function ChatPanel({
  messages,
  input,
  handleInputChange,
  handleSubmit,
  isLoading,
  onQuickReply,
  error,
}: ChatPanelProps) {
  const suggestions = [
    "Order something spicy under 300 in 30 minutes",
    "Get me a light jain lunch",
    "Teekha veg biryani sasta aur jaldi",
    "Order 10 paneer biryanis for the office",
  ];

  const lastAssistant = [...messages]
    .reverse()
    .find((m) => m.role === "assistant");
  const lastPreview = lastAssistant?.toolInvocations?.find(
    (t) => t.toolName === "preview_order" && t.state === "result"
  ) as { result?: ToolTraceResult } | undefined;
  const previewData = lastPreview?.result?.data as
    | {
        confirmation_id?: string;
        requires_second_confirm?: boolean;
        total_inr?: number;
      }
    | undefined;
  const alreadyPlaced = lastAssistant?.toolInvocations?.some(
    (t) =>
      t.toolName === "place_order" &&
      t.state === "result" &&
      !(t as { result?: ToolTraceResult }).result?.isError
  );

  return (
    <div className="flex flex-col h-[calc(100vh-8.5rem)] rounded-2xl border border-slate-800 bg-[#121621] overflow-hidden">
      <div className="flex items-center justify-between border-b border-slate-800 px-4 py-3">
        <div className="flex items-center gap-2">
          <Sparkles className="h-4 w-4 text-orange-400" />
          <h2 className="text-sm font-semibold text-slate-100">
            Genie Streaming Agent
          </h2>
          <span className="rounded-full bg-orange-500/15 px-2 py-0.5 text-[11px] font-medium text-orange-300">
            MCP Streamable HTTP
          </span>
        </div>
        {isLoading && (
          <span className="text-xs text-orange-300 animate-pulse">
            Thinking &amp; calling tools...
          </span>
        )}
      </div>

      <div className="flex-1 overflow-y-auto p-4 space-y-4">
        {messages.length === 0 && (
          <div className="flex flex-col items-center justify-center h-full text-center px-4">
            <div className="rounded-full bg-orange-500/10 p-3 mb-3">
              <Sparkles className="h-6 w-6 text-orange-400" />
            </div>
            <h3 className="text-base font-semibold text-slate-100 mb-1">
              What are you craving today?
            </h3>
            <p className="text-xs text-slate-400 max-w-md mb-4">
              Twiggy Genie enforces your diet, allergen bitmasks, budget, and
              confirmation gates in Rust before any order is placed.
            </p>
            <div className="flex flex-wrap justify-center gap-2 max-w-lg">
              {suggestions.map((s) => (
                <button
                  key={s}
                  type="button"
                  onClick={() => onQuickReply(s)}
                  className="rounded-full border border-slate-700 bg-slate-800/60 px-3 py-1.5 text-xs text-slate-200 hover:border-orange-500/60 hover:bg-slate-800 transition-colors"
                >
                  {s}
                </button>
              ))}
            </div>
          </div>
        )}

        {messages.map((m) => (
          <div
            key={m.id}
            className={`flex flex-col ${
              m.role === "user" ? "items-end" : "items-start"
            }`}
          >
            <div
              className={`max-w-[85%] rounded-2xl px-4 py-2.5 text-sm leading-relaxed ${
                m.role === "user"
                  ? "bg-orange-600 text-white"
                  : "bg-slate-800/80 text-slate-100 border border-slate-700/70"
              }`}
            >
              {m.toolInvocations && m.toolInvocations.length > 0 && (
                <div className="mb-2 space-y-1">
                  {m.toolInvocations.map((inv) => (
                    <ToolInvocationCard
                      key={inv.toolCallId}
                      toolName={inv.toolName}
                      args={inv.args}
                      state={inv.state}
                      result={
                        "result" in inv
                          ? (inv.result as ToolTraceResult)
                          : undefined
                      }
                    />
                  ))}
                </div>
              )}
              {m.content && <FormattedMessage content={m.content} />}
            </div>
          </div>
        ))}

        {error && (
          <div className="rounded-xl border border-red-500/40 bg-red-500/10 p-3 text-xs text-red-300 flex items-center gap-2">
            <AlertTriangle className="h-4 w-4 shrink-0" />
            <span>{error.message}</span>
          </div>
        )}
      </div>

      {previewData?.confirmation_id && !alreadyPlaced && !isLoading && (
        <div className="border-t border-slate-800 bg-slate-900/80 px-4 py-2.5 flex flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-slate-300">
            Ready to confirm{" "}
            <span className="font-mono text-orange-300">
              ₹{previewData.total_inr}
            </span>
            {previewData.requires_second_confirm && (
              <span className="ml-2 rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] text-amber-300 font-semibold">
                &gt; ₹2,000 High-Value Gate
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() =>
                onQuickReply(
                  previewData.requires_second_confirm
                    ? `Yes, I explicitly confirm this high-value order (₹${previewData.total_inr}) with confirmation_id ${previewData.confirmation_id}.`
                    : `Yes, confirm and place the order with confirmation_id ${previewData.confirmation_id}.`
                )
              }
              className="rounded-lg bg-emerald-600 hover:bg-emerald-500 px-3 py-1.5 text-xs font-semibold text-white transition-colors"
            >
              {previewData.requires_second_confirm
                ? "Confirm High-Value Order"
                : "Confirm Order"}
            </button>
            <button
              type="button"
              onClick={() => onQuickReply("Cancel, don't place the order yet.")}
              className="rounded-lg border border-slate-700 bg-slate-800 hover:bg-slate-700 px-3 py-1.5 text-xs font-medium text-slate-200 transition-colors"
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      <form
        onSubmit={handleSubmit}
        className="border-t border-slate-800 p-3 flex items-center gap-2 bg-slate-900/50"
      >
        <input
          value={input}
          onChange={handleInputChange}
          placeholder="Ask Genie to find & order food (e.g., 'teekha veg under 300')..."
          className="flex-1 rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2.5 text-sm text-slate-100 placeholder:text-slate-500 focus:border-orange-500 focus:outline-none"
        />
        <button
          type="submit"
          disabled={isLoading || !input.trim()}
          className="rounded-xl bg-orange-600 hover:bg-orange-500 disabled:opacity-40 px-4 py-2.5 text-sm font-semibold text-white flex items-center gap-1.5 transition-colors"
        >
          <Send className="h-4 w-4" />
          <span>Send</span>
        </button>
      </form>
    </div>
  );
}
