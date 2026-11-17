import { createContext, useContext, useEffect, useState, type ReactNode } from "react";

export type ThemeSetting = "system" | "light" | "dark";

interface ThemeCtx {
  setting: ThemeSetting;
  resolved: "light" | "dark";
  setSetting: (t: ThemeSetting) => void;
}

const Ctx = createContext<ThemeCtx>({ setting: "system", resolved: "light", setSetting: () => {} });

const media = window.matchMedia("(prefers-color-scheme: dark)");

function resolve(setting: ThemeSetting): "light" | "dark" {
  return setting === "dark" || (setting === "system" && media.matches) ? "dark" : "light";
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [setting, setSettingState] = useState<ThemeSetting>(
    () => (localStorage.getItem("theme") as ThemeSetting) || "system",
  );
  const [resolved, setResolved] = useState(() => resolve(setting));

  useEffect(() => {
    const apply = () => {
      const r = resolve(setting);
      setResolved(r);
      document.documentElement.classList.toggle("dark", r === "dark");
      document.documentElement.dataset.theme = r;
    };
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [setting]);

  const setSetting = (t: ThemeSetting) => {
    localStorage.setItem("theme", t);
    setSettingState(t);
  };

  return <Ctx.Provider value={{ setting, resolved, setSetting }}>{children}</Ctx.Provider>;
}

export const useTheme = () => useContext(Ctx);

/** Reads a CSS custom property from the root element (current theme). */
export function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}
