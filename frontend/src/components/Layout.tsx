import { useQuery } from "@tanstack/react-query";
import { Link, Outlet, useNavigate, useRouterState } from "@tanstack/react-router";
import clsx from "clsx";
import {
  BarChart3,
  ClipboardCheck,
  House,
  Menu,
  Package,
  Receipt,
  Scale,
  Settings,
  TrendingUp,
  Upload,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, LOGGED_OUT_EVENT, unwrap } from "../api/client";
import { useAuth } from "../auth";
import { UploadDialog } from "./UploadDialog";

const NAV = [
  { to: "/", key: "nav.dashboard", icon: House },
  { to: "/receipts", key: "nav.receipts", icon: Receipt },
  { to: "/review", key: "nav.review", icon: ClipboardCheck },
  { to: "/products", key: "nav.products", icon: Package },
  { to: "/spending", key: "nav.spending", icon: BarChart3 },
  { to: "/prices", key: "nav.prices", icon: TrendingUp },
  { to: "/compare", key: "nav.compare", icon: Scale },
  { to: "/settings", key: "nav.settings", icon: Settings },
] as const;

export function Layout() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const readOnly = useAuth().user?.read_only ?? false;
  const [uploadOpen, setUploadOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const pathname = useRouterState({ select: (s) => s.location.pathname });

  useEffect(() => setMenuOpen(false), [pathname]);

  useEffect(() => {
    const onLoggedOut = () => navigate({ to: "/login" });
    window.addEventListener(LOGGED_OUT_EVENT, onLoggedOut);
    return () => window.removeEventListener(LOGGED_OUT_EVENT, onLoggedOut);
  }, [navigate]);

  // Open review items, shown as a badge. Refreshes while receipts are being processed.
  const summary = useQuery({
    queryKey: ["stats", "summary", "badge"],
    queryFn: () => unwrap(api.GET("/api/v1/stats/summary")),
    refetchInterval: 30_000,
  });
  const openReviews = summary.data?.open_reviews ?? 0;

  const nav = (
    <nav className="flex flex-col gap-0.5" aria-label={t("nav.main")}>
      {NAV.map(({ to, key, icon: Icon }) => (
        <Link
          key={to}
          to={to}
          activeOptions={{ exact: to === "/" }}
          className="flex items-center gap-3 rounded-lg px-3 py-2 text-sm text-ink-2 hover:bg-surface-0 hover:text-ink"
          activeProps={{ className: "!bg-surface-0 !text-ink font-medium" }}
        >
          <Icon className="size-4.5" aria-hidden />
          <span className="flex-1">{t(key)}</span>
          {to === "/review" && openReviews > 0 && (
            <span className="tabular rounded-full bg-accent px-1.5 text-xs font-medium text-accent-contrast">
              {openReviews}
            </span>
          )}
        </Link>
      ))}
    </nav>
  );

  const uploadButton = (
    <button
      onClick={() => setUploadOpen(true)}
      className="flex w-full items-center justify-center gap-2 rounded-lg bg-accent px-3 py-2.5 text-sm font-medium text-accent-contrast hover:brightness-110"
    >
      <Upload className="size-4" aria-hidden />
      {t("upload.button")}
    </button>
  );

  return (
    <div className="min-h-dvh lg:flex">
      {/* Desktop sidebar */}
      <aside className="sticky top-0 hidden h-dvh w-60 shrink-0 flex-col gap-5 border-r border-line bg-surface-1 p-4 lg:flex">
        <Brand />
        {!readOnly && uploadButton}
        {nav}
      </aside>

      {/* Mobile top bar */}
      <header className="sticky top-0 z-30 flex items-center justify-between border-b border-line bg-surface-1/95 px-4 py-3 backdrop-blur lg:hidden">
        <Brand />
        <button
          onClick={() => setMenuOpen((o) => !o)}
          className="rounded-lg p-2 text-ink-2 hover:bg-surface-0"
          aria-label={t("nav.menu")}
          aria-expanded={menuOpen}
        >
          {menuOpen ? <X className="size-5" /> : <Menu className="size-5" />}
          {!menuOpen && openReviews > 0 && <span className="sr-only">{t("review.open", { count: openReviews })}</span>}
        </button>
      </header>
      {menuOpen && (
        <div className="fixed inset-x-0 top-[57px] bottom-0 z-20 overflow-y-auto bg-surface-1 p-4 lg:hidden">{nav}</div>
      )}

      <main className={clsx("mx-auto w-full max-w-6xl flex-1 px-4 pt-5 pb-28 sm:px-6 lg:px-8 lg:pt-8 lg:pb-12")}>
        {readOnly && (
          <p role="status" className="mb-5 rounded-lg border border-line bg-surface-1 px-3 py-2 text-sm text-ink-2">
            {t("nav.readOnly")}
          </p>
        )}
        <Outlet />
      </main>

      {!readOnly && (
        <>
          {/* Mobile upload button */}
          <button
            onClick={() => setUploadOpen(true)}
            className="fixed right-5 bottom-5 z-20 flex size-14 items-center justify-center rounded-full bg-accent text-accent-contrast shadow-lg lg:hidden"
            aria-label={t("upload.button")}
          >
            <Upload className="size-6" />
          </button>
          <UploadDialog open={uploadOpen} onClose={() => setUploadOpen(false)} />
        </>
      )}
    </div>
  );
}

function Brand() {
  return (
    <Link to="/" className="flex items-center gap-2 text-ink">
      <img src="favicon.svg" alt="" className="size-7" />
      <span className="font-semibold tracking-tight">Matoversikt</span>
    </Link>
  );
}
