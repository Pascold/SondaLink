import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

import logo from "../../../assets/icon/sondalink.svg";
import { api, type AppInfo } from "@/lib/api";
import { followSystemTheme } from "@/lib/theme";

export function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    api.appInfo().then(setInfo, (error) => setFailed(String(error)));
  }, []);
  // The window starts hidden and is shown with the right theme, so it never
  // flashes white.
  useEffect(() => {
    const stop = followSystemTheme();
    getCurrentWindow()
      .show()
      .catch(() => {});
    return stop;
  }, []);
  if (failed) return <p className="selectable p-6 text-destructive">{failed}</p>;
  if (!info) return null;
  return (
    <main className="flex h-full flex-col items-center justify-center gap-3 p-8 text-center">
      <img src={logo} alt="" className="size-20" draggable={false} />
      <h1 className="text-2xl font-semibold tracking-tight">{info.name}</h1>
      <p className="text-xs text-muted-foreground tabular-nums">v{info.version}</p>
    </main>
  );
}
