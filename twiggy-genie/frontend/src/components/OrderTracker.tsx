"use client";

import React, { useEffect, useState } from "react";
import { PackageCheck, XOctagon, Radio } from "lucide-react";

export interface OrderData {
  order_id: string;
  restaurant_id: string;
  restaurant_name: string;
  total_inr: number;
  delivery_address: string;
  eta_minutes: number;
  status: string;
}

interface OrderTrackerProps {
  order: OrderData | null;
  token: string;
  backendUrl: string;
  onCancelOrder: (orderId: string) => void;
  onStatusChange: (status: string, eta: number) => void;
}

const STEPS = [
  "PLACED",
  "ACCEPTED",
  "PREPARING",
  "OUT_FOR_DELIVERY",
  "DELIVERED",
];

export default function OrderTracker({
  order,
  token,
  backendUrl,
  onCancelOrder,
  onStatusChange,
}: OrderTrackerProps) {
  const [liveStatus, setLiveStatus] = useState<string>(order?.status ?? "");
  const [liveEta, setLiveEta] = useState<number>(order?.eta_minutes ?? 0);

  useEffect(() => {
    if (!order) return;
    setLiveStatus(order.status);
    setLiveEta(order.eta_minutes);

    if (order.status === "DELIVERED" || order.status === "CANCELLED") {
      return;
    }

    const controller = new AbortController();
    (async () => {
      try {
        const res = await fetch(
          `${backendUrl}/api/orders/${order.order_id}/stream`,
          {
            headers: { Authorization: `Bearer ${token}` },
            signal: controller.signal,
          }
        );
        if (!res.body) return;
        const reader = res.body.getReader();
        const decoder = new TextDecoder();
        let buffer = "";
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          buffer += decoder.decode(value, { stream: true });
          const lines = buffer.split("\n");
          buffer = lines.pop() ?? "";
          for (const line of lines) {
            if (line.startsWith("data:")) {
              try {
                const ev = JSON.parse(line.slice(5).trim());
                if (ev.status) {
                  setLiveStatus(ev.status);
                  setLiveEta(ev.eta_minutes ?? 0);
                  onStatusChange(ev.status, ev.eta_minutes ?? 0);
                }
              } catch {
                // ignore malformed chunk
              }
            }
          }
        }
      } catch {
        // stream aborted on unmount
      }
    })();

    return () => controller.abort();
  }, [order?.order_id, token, backendUrl]);

  if (!order) {
    return (
      <div className="rounded-2xl border border-slate-800 bg-[#121621] p-4">
        <div className="flex items-center gap-2 mb-2">
          <PackageCheck className="h-4 w-4 text-orange-400" />
          <h2 className="text-sm font-semibold text-slate-100">
            Live Order Tracker
          </h2>
        </div>
        <p className="text-xs text-slate-500">
          No active order yet. Confirm a cart preview to start live SSE
          tracking.
        </p>
      </div>
    );
  }

  const currentIdx = STEPS.indexOf(liveStatus);
  const canCancel =
    liveStatus === "PLACED" ||
    liveStatus === "ACCEPTED" ||
    liveStatus === "PREPARING";

  return (
    <div className="rounded-2xl border border-slate-800 bg-[#121621] p-4 space-y-3">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2">
          <Radio className="h-4 w-4 text-emerald-400 animate-pulse" />
          <h2 className="text-sm font-semibold text-slate-100">
            Order {order.order_id.slice(0, 12)}
          </h2>
        </div>
        <span className="rounded-full bg-orange-500/15 px-2.5 py-0.5 text-[11px] font-semibold text-orange-300">
          {liveStatus}
        </span>
      </div>

      <div className="text-xs text-slate-400 space-y-0.5">
        <div className="text-slate-200 font-medium">
          {order.restaurant_name} · ₹{order.total_inr}
        </div>
        <div>Delivering to: {order.delivery_address}</div>
        {liveStatus !== "DELIVERED" && liveStatus !== "CANCELLED" && (
          <div className="text-emerald-300">ETA: ~{liveEta} mins</div>
        )}
      </div>

      {liveStatus === "CANCELLED" ? (
        <div className="rounded-xl border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
          This order was cancelled.
        </div>
      ) : (
        <div className="space-y-2 pt-1">
          {STEPS.map((step, idx) => {
            const reached = idx <= currentIdx;
            return (
              <div key={step} className="flex items-center gap-2.5 text-xs">
                <span
                  className={`h-2.5 w-2.5 rounded-full ${
                    reached
                      ? "bg-emerald-400 ring-4 ring-emerald-500/20"
                      : "bg-slate-700"
                  }`}
                />
                <span
                  className={
                    reached ? "text-slate-100 font-medium" : "text-slate-500"
                  }
                >
                  {step.replaceAll("_", " ")}
                </span>
              </div>
            );
          })}
        </div>
      )}

      {canCancel && (
        <button
          type="button"
          onClick={() => onCancelOrder(order.order_id)}
          className="w-full rounded-xl border border-red-500/40 bg-red-500/10 hover:bg-red-500/20 py-2 text-xs font-semibold text-red-300 flex items-center justify-center gap-1.5 transition-colors"
        >
          <XOctagon className="h-3.5 w-3.5" />
          Cancel Order
        </button>
      )}
    </div>
  );
}
