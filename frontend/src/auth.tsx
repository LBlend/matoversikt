import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { api, LOGGED_OUT_EVENT, tokenStore, unwrap, type S } from "./api/client";
import i18n, { type Lang } from "./i18n";

interface AuthCtx {
  token: string | null;
  user: S["User"] | undefined;
  signIn: (token: string) => void;
  signOut: () => Promise<void>;
  setLanguage: (lang: Lang) => Promise<void>;
}

const Ctx = createContext<AuthCtx | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const qc = useQueryClient();
  const [token, setToken] = useState(tokenStore.get());

  const me = useQuery({
    queryKey: ["me", token],
    queryFn: () => unwrap(api.GET("/api/v1/auth/me")),
    enabled: !!token,
    staleTime: 5 * 60_000,
  });

  // Follow the language stored on the account (same language on every device).
  useEffect(() => {
    const locale = me.data?.locale;
    if (locale && locale !== i18n.language) i18n.changeLanguage(locale);
  }, [me.data?.locale]);

  useEffect(() => {
    const onLoggedOut = () => {
      setToken(null);
      qc.clear();
    };
    window.addEventListener(LOGGED_OUT_EVENT, onLoggedOut);
    return () => window.removeEventListener(LOGGED_OUT_EVENT, onLoggedOut);
  }, [qc]);

  const signIn = useCallback((t: string) => {
    tokenStore.set(t);
    setToken(t);
  }, []);

  const signOut = useCallback(async () => {
    await api.POST("/api/v1/auth/logout").catch(() => {});
    tokenStore.clear();
    setToken(null);
    qc.clear();
  }, [qc]);

  const setLanguage = useCallback(
    async (lang: Lang) => {
      await i18n.changeLanguage(lang);
      if (tokenStore.get()) {
        await api.PATCH("/api/v1/auth/me", { body: { locale: lang } });
        qc.invalidateQueries({ queryKey: ["me"] });
      }
    },
    [qc],
  );

  return <Ctx.Provider value={{ token, user: me.data, signIn, signOut, setLanguage }}>{children}</Ctx.Provider>;
}

export function useAuth() {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error("useAuth outside AuthProvider");
  return ctx;
}
