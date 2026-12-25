"use client";

import React from "react";
import { ShoppingBag, AlertTriangle, Trash2, Clock } from "lucide-react";

export interface CartItem {
  dish_id: string;
  name: string;
  veg_type: string;
  jain_friendly: boolean;
  spice_level: number;
  allergens: string[];
  unit_price: number;
  quantity: number;
  line_total: number;
}

export interface CartData {
  restaurant_id: string | null;
  restaurant_name: string | null;
  is_open: boolean | null;
  items: CartItem[];
  total_inr: number;
  user_budget: number;
  over_budget: boolean;
  requires_second_confirm_above_2000: boolean;
  eta_minutes: number | null;
}

export interface UserProfile {
  id: string;
  city: string;
  address: string;
  diet: string;
  allergens: string[];
  default_budget: number;
}

interface CartPanelProps {
  cart: CartData | null;
  profile: UserProfile | null;
  onClearCart: () => void;
}

export default function CartPanel({
  cart,
  profile,
  onClearCart,
}: CartPanelProps) {
  const total = cart?.total_inr ?? 0;
  const budget = cart?.user_budget ?? profile?.default_budget ?? 500;
  const pct = Math.min(100, Math.round((total / Math.max(1, budget)) * 100));

  return (
    <div className="rounded-2xl border border-slate-800 bg-[#121621] p-4 space-y-3">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2">
          <ShoppingBag className="h-4 w-4 text-orange-400" />
          <h2 className="text-sm font-semibold text-slate-100">Live Cart</h2>
        </div>
        {cart && cart.items.length > 0 && (
          <button
            type="button"
            onClick={onClearCart}
            className="text-xs text-slate-400 hover:text-red-400 flex items-center gap-1 transition-colors"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Clear
          </button>
        )}
      </div>

      {profile && (
        <div className="flex flex-wrap gap-1.5 text-[11px]">
          <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-300 font-medium">
            Diet: {profile.diet}
          </span>
          <span className="rounded-full bg-sky-500/15 px-2 py-0.5 text-sky-300 font-medium">
            {profile.city}
          </span>
          <span className="rounded-full bg-slate-800 px-2 py-0.5 text-slate-300">
            Budget: ₹{profile.default_budget}
          </span>
          {profile.allergens.length > 0 && (
            <span className="rounded-full bg-rose-500/15 px-2 py-0.5 text-rose-300 font-medium">
              No: {profile.allergens.join(", ")}
            </span>
          )}
        </div>
      )}

      {!cart || cart.items.length === 0 ? (
        <div className="rounded-xl border border-dashed border-slate-800 py-6 text-center text-xs text-slate-500">
          Your cart is empty. Ask Genie to add a dish!
        </div>
      ) : (
        <div className="space-y-3">
          <div className="flex items-center justify-between text-xs text-slate-300">
            <span className="font-medium text-slate-100">
              {cart.restaurant_name} ({cart.restaurant_id})
            </span>
            {cart.eta_minutes && (
              <span className="flex items-center gap-1 text-slate-400">
                <Clock className="h-3.5 w-3.5" /> {cart.eta_minutes} min
              </span>
            )}
          </div>

          <div className="divide-y divide-slate-800/80 rounded-xl border border-slate-800 bg-slate-950/50">
            {cart.items.map((item) => (
              <div
                key={item.dish_id}
                className="flex items-center justify-between px-3 py-2 text-xs"
              >
                <div>
                  <div className="font-medium text-slate-100">
                    {item.quantity}x {item.name}
                  </div>
                  <div className="text-[11px] text-slate-400">
                    {item.dish_id} · {item.veg_type} · Spice {item.spice_level}/5
                  </div>
                </div>
                <div className="font-mono font-semibold text-slate-200">
                  ₹{item.line_total}
                </div>
              </div>
            ))}
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-xs">
              <span className="text-slate-400">Budget Usage</span>
              <span
                className={
                  cart.over_budget
                    ? "font-semibold text-amber-300"
                    : "text-slate-300"
                }
              >
                ₹{total} / ₹{budget}
              </span>
            </div>
            <div className="h-2 w-full rounded-full bg-slate-800 overflow-hidden">
              <div
                className={`h-full transition-all ${
                  cart.over_budget ? "bg-amber-500" : "bg-emerald-500"
                }`}
                style={{ width: `${pct}%` }}
              />
            </div>
          </div>

          {cart.requires_second_confirm_above_2000 && (
            <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-200">
              <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
              <span>
                High-value order (&gt; ₹2,000): requires explicit second
                confirmation before placement.
              </span>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
