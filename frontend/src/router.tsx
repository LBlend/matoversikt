import { createRootRoute, createRoute, createRouter, Outlet, redirect } from "@tanstack/react-router";
import { basePath, tokenStore } from "./api/client";
import { Layout } from "./components/Layout";
import { ComparePage } from "./pages/Compare";
import { DashboardPage } from "./pages/Dashboard";
import { InflationPage } from "./pages/Inflation";
import { LoginPage, OidcCallbackPage } from "./pages/Login";
import { ProductPage } from "./pages/Product";
import { ProductsPage } from "./pages/Products";
import { ReceiptPage } from "./pages/Receipt";
import { ReceiptsPage } from "./pages/Receipts";
import { ReviewPage } from "./pages/Review";
import { SettingsPage } from "./pages/Settings";
import { SpendingPage } from "./pages/Spending";

const rootRoute = createRootRoute({ component: Outlet });

const loginRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/login",
  beforeLoad: () => {
    if (tokenStore.get()) throw redirect({ to: "/" });
  },
  component: LoginPage,
});

const callbackRoute = createRoute({ getParentRoute: () => rootRoute, path: "/login/callback", component: OidcCallbackPage });

const appRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "app",
  beforeLoad: () => {
    if (!tokenStore.get()) throw redirect({ to: "/login" });
  },
  component: Layout,
});

const dashboardRoute = createRoute({ getParentRoute: () => appRoute, path: "/", component: DashboardPage });

export interface ReceiptsSearch {
  status?: string;
}
const receiptsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/receipts",
  validateSearch: (s: Record<string, unknown>): ReceiptsSearch => ({
    status: typeof s.status === "string" ? s.status : undefined,
  }),
  component: ReceiptsPage,
});

export const receiptRoute = createRoute({ getParentRoute: () => appRoute, path: "/receipts/$id", component: ReceiptPage });
const reviewRoute = createRoute({ getParentRoute: () => appRoute, path: "/review", component: ReviewPage });

export interface ProductsSearch {
  q?: string;
  tag?: string;
}
const productsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/products",
  validateSearch: (s: Record<string, unknown>): ProductsSearch => ({
    q: typeof s.q === "string" && s.q ? s.q : undefined,
    tag: typeof s.tag === "string" && s.tag ? s.tag : undefined,
  }),
  component: ProductsPage,
});

export const productRoute = createRoute({ getParentRoute: () => appRoute, path: "/products/$id", component: ProductPage });
const spendingRoute = createRoute({ getParentRoute: () => appRoute, path: "/spending", component: SpendingPage });
const inflationRoute = createRoute({ getParentRoute: () => appRoute, path: "/prices", component: InflationPage });
const compareRoute = createRoute({ getParentRoute: () => appRoute, path: "/compare", component: ComparePage });
const settingsRoute = createRoute({ getParentRoute: () => appRoute, path: "/settings", component: SettingsPage });

const routeTree = rootRoute.addChildren([
  loginRoute,
  callbackRoute,
  appRoute.addChildren([
    dashboardRoute,
    receiptsRoute,
    receiptRoute,
    reviewRoute,
    productsRoute,
    productRoute,
    spendingRoute,
    inflationRoute,
    compareRoute,
    settingsRoute,
  ]),
]);

export const router = createRouter({ routeTree, basepath: basePath || "/", defaultPreload: "intent" });

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}
