import { useState } from "react";

import logo from "../../../../assets/icon/sondalink.svg";
import { ThirdPartyLicenses } from "@/components/shell/ThirdPartyLicenses";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import type { AppInfo } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { openOutside, useApp } from "@/stores/app";

export function AboutDialog({ app }: { app: AppInfo }) {
  const { t, tf } = useI18n();
  const open = useApp((s) => s.aboutOpen);
  const [licenses, setLicenses] = useState(false);
  const setOpen = (aboutOpen: boolean) => useApp.setState({ aboutOpen });
  return (
    <>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-sm" showCloseButton={false}>
          <div className="flex flex-col items-center gap-1.5 pt-2 text-center">
            <img src={logo} alt="" className="mb-2 size-16" draggable={false} />
            <DialogTitle className="text-xl">{app.name}</DialogTitle>
            <p className="selectable text-muted-foreground tabular-nums">
              {tf("about.version", { version: app.version })}
            </p>
            <DialogDescription className="mt-2">{t("start.tagline")}</DialogDescription>
            <p>{tf("about.by", { author: app.author })}</p>
            <button type="button" className="text-primary hover:underline" onClick={() => openOutside("repository")}>
              {app.repositoryUrl}
            </button>
            <p className="text-xs text-muted-foreground">{t("about.license")}</p>
            <div className="mt-4 flex gap-2">
              <Button variant="outline" onClick={() => setLicenses(true)}>
                {t("about.third_party")}
              </Button>
              <Button variant="secondary" onClick={() => setOpen(false)}>
                {t("common.close")}
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>
      {/* The notices of what the app bundles, so a copy of the binary
          carries them too. */}
      <Dialog open={licenses} onOpenChange={setLicenses}>
        {/* No first focus: it would mark the first section as if chosen. */}
        <DialogContent className="sm:max-w-3xl" onOpenAutoFocus={(e) => e.preventDefault()}>
          <DialogTitle>{t("about.third_party")}</DialogTitle>
          <DialogDescription>{t("about.third_party_hint")}</DialogDescription>
          <ThirdPartyLicenses />
        </DialogContent>
      </Dialog>
    </>
  );
}
