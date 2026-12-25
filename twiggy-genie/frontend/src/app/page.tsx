"use client";

import React, { useCallback, useEffect, useState } from "react";
import { useChat } from "ai/react";
import ChatPanel from "@/components/ChatPanel";
import CartPanel, { CartData, UserProfile } from "@/components/CartPanel";
import OrderTracker, { OrderData } from "@/components/OrderTracker";
import { UtensilsCrossed, UserCheck } from "lucide-react";

const BACKEND_URL =
  process.env.NEXT_PUBLIC_BACKEND_URL || "http://127.0.0.1:8080";

const PERSONAS = [
  {
    label: "Bengaluru · Veg · No Peanut",
    diet: "veg",
    allergens: ["peanut"],
    city: "Bengaluru",
    budget: 500,
  },
  {
    label: "Mumbai · Jain · No Gluten",
    diet: "jain",
    allergens: ["gluten"],
    city: "Mumbai",
    budget: 600,
  },
  {
    label: "Chennai · NonVeg · No Shellfish",
    diet: "nonveg",
    allergens: ["shellfish"],
    city: "Chennai",
    budget: 800,
  },
  {
    label: "Pune · Veg · Office (₹3000)",
    diet: "veg",
    allergens: [],
    city: "Pune",
    budget: 3000,
  },
];

export default function HomePage() {
  const [token, setToken] = useState<string>("");
  const [authError, setAuthError] = useState<string>("");
  const [profile, setProfile] = useState<UserProfile | null>(null);
  const [cart, setCart] = useState<CartData | null>(null);
  const [latestOrder, setLatestOrder] = useState<OrderData | null>(null);
  const [selectedPersona, setSelectedPersona] = useState(0);

  const refreshState = useCallback(async (authToken: string) => {
    if (!authToken) return;
    try {
      const [meRes, cartRes, ordersRes] = await Promise.all([
        fetch(`${BACKEND_URL}/api/me`, {
          headers: { Authorization: `Bearer ${authToken}` },
        }),
        fetch(`${BACKEND_URL}/api/cart`, {
          headers: { Authorization: `Bearer ${authToken}` },
        }),
        fetch(`${BACKEND_URL}/api/orders`, {
          headers: { Authorization: `Bearer ${authToken}` },
        }),
      ]);
      if (meRes.ok) setProfile(await meRes.json());
      if (cartRes.ok) setCart(await cartRes.json());
      if (ordersRes.ok) {
        const list = await ordersRes.json();
        setLatestOrder(Array.isArray(list) && list.length > 0 ? list[0] : null);
      }
    } catch {
      // backend might still be starting
    }
  }, []);

  const switchPersona = useCallback(
    async (idx: number): Promise<string> => {
      setSelectedPersona(idx);
      const p = PERSONAS[idx];
      try {
        const res = await fetch(`${BACKEND_URL}/api/eval/token`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(p),
        });
        if (res.ok) {
          const data = await res.json();
          setToken(data.token);
          setAuthError("");
          await refreshState(data.token);
          return data.token;
        } else {
          setAuthError(`Backend returned ${res.status}`);
        }
      } catch {
        setAuthError(`Cannot reach backend at ${BACKEND_URL}`);
      }
      return "";
    },
    [refreshState]
  );

  useEffect(() => {
    switchPersona(0);
  }, [switchPersona]);

  const {
    messages,
    input,
    handleInputChange,
    handleSubmit: rawHandleSubmit,
    isLoading,
    append,
    setMessages,
    error,
  } = useChat({
    api: "/api/chat",
    body: { token },
    onFinish: () => {
      refreshState(token);
    },
  });

  const handleSubmit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    let activeToken = token;
    if (!activeToken) {
      activeToken = await switchPersona(selectedPersona);
    }
    if (!activeToken) return;
    rawHandleSubmit(e, { body: { token: activeToken } });
  };

  const handleQuickReply = async (text: string) => {
    let activeToken = token;
    if (!activeToken) {
      activeToken = await switchPersona(selectedPersona);
    }
    if (!activeToken) return;
    append({ role: "user", content: text }, { body: { token: activeToken } });
  };

  const handleClearCart = async () => {
    if (!token) return;
    await fetch(`${BACKEND_URL}/api/cart`, {
      method: "DELETE",
      headers: { Authorization: `Bearer ${token}` },
    });
    await refreshState(token);
  };

  const handleCancelOrder = async (orderId: string) => {
    if (!token) return;
    await fetch(`${BACKEND_URL}/api/orders/${orderId}/cancel`, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}` },
    });
    await refreshState(token);
  };

  return (
    <div className="min-h-screen bg-[#0b0d12] text-slate-100">
      <header className="border-b border-slate-800 bg-[#10141e] px-6 py-3">
        <div className="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-orange-600 text-white">
              <UtensilsCrossed className="h-5 w-5" />
            </div>
            <div>
              <h1 className="text-base font-bold tracking-tight">
                Twiggy Genie
              </h1>
              <p className="text-[11px] text-slate-400">
                Rust Commerce + Streamable HTTP MCP + Next.js
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            {authError && (
              <button
                type="button"
                onClick={() => switchPersona(selectedPersona)}
                className="rounded-lg border border-red-500/40 bg-red-500/10 px-2.5 py-1 text-[11px] text-red-300 hover:bg-red-500/20"
              >
                {authError} (Retry)
              </button>
            )}
            <UserCheck className="h-4 w-4 text-emerald-400" />
            <span className="text-xs text-slate-400">Test Persona:</span>
            <select
              value={selectedPersona}
              onChange={(e) => {
                setMessages([]);
                switchPersona(Number(e.target.value));
              }}
              className="rounded-lg border border-slate-700 bg-slate-900 px-2.5 py-1.5 text-xs text-slate-100 focus:border-orange-500 focus:outline-none"
            >
              {PERSONAS.map((p, idx) => (
                <option key={p.label} value={idx}>
                  {p.label}
                </option>
              ))}
            </select>
          </div>
        </div>
      </header>

      <main className="mx-auto grid max-w-7xl grid-cols-1 gap-4 p-4 lg:grid-cols-12">
        <section className="lg:col-span-8">
          <ChatPanel
            messages={messages}
            input={input}
            handleInputChange={handleInputChange}
            handleSubmit={handleSubmit}
            isLoading={isLoading}
            onQuickReply={handleQuickReply}
            error={error}
          />
        </section>

        <aside className="space-y-4 lg:col-span-4">
          <CartPanel
            cart={cart}
            profile={profile}
            onClearCart={handleClearCart}
          />
          <OrderTracker
            order={latestOrder}
            token={token}
            backendUrl={BACKEND_URL}
            onCancelOrder={handleCancelOrder}
            onStatusChange={(status, eta) => {
              setLatestOrder((prev) =>
                prev ? { ...prev, status, eta_minutes: eta } : null
              );
            }}
          />
        </aside>
      </main>
    </div>
  );
}
