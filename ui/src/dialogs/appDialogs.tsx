import React from "react";
import { isTauri } from "../bridge";
import { AboutPanel, type AboutTab } from "../components/AboutDialog";
import { ExportDialog } from "../components/ExportDialog";
import { MissingPluginsDialog } from "../components/MissingPluginsDialog";
import { PluginFoldersDialog } from "../components/PluginFoldersDialog";
import { SaveVersionDialog } from "../components/SaveVersionDialog";
import type { ExportFormat, Project, RescanResult } from "../types";
import { vcsApi, type PluginNeed } from "../vcs/vcsApi";
import { defineDialog, openDialog, type DialogDef } from "./dialogStore";

/** What the app gives the dialogs that work on the open project. */
export interface AppDialogContext {
  project: Project;
  sampleRate: number;
  setHint: (text: string) => void;
  onPluginsInstalled: () => Promise<void>;
  onPluginFoldersScanned: (scan: RescanResult) => void;
  /** The project's file, after asking for one if it has none. `null` if the user cancelled. */
  ensureProjectFile: () => Promise<string | null>;
}

/** The dialogs that need the open project. Others live with their feature. */
export function appDialogs(ctx: AppDialogContext): DialogDef[] {
  const always = [
    defineDialog<{ tab: AboutTab }>({
      id: "about",
      title: "About Ghostnote",
      keywords: "version license changelog what's new о программе версия",
      prepare: (args) => ({ tab: args?.tab ?? "about" }),
      render: ({ args, close }) => <AboutPanel initialTab={args.tab} onClose={close} />,
    }),
    defineDialog<{ format: ExportFormat }>({
      id: "export",
      title: "Export song",
      keywords: "render wav mp3 stems bounce экспорт сохранить звук",
      fields: [
        { id: "format", label: "Export format", keywords: "wav mp3 stems формат" },
        { id: "quality", label: "Export quality", keywords: "bitrate bit depth качество битрейт" },
        { id: "sampleRate", label: "Export sample rate", keywords: "44.1 48 khz частота" },
      ],
      prepare: (args) => ({ format: args?.format ?? "wav" }),
      render: ({ args, close }) => (
        <ExportDialog project={ctx.project} initialFormat={args.format} sampleRate={ctx.sampleRate} onClose={close} onSetHint={ctx.setHint} />
      ),
    }),
  ];
  if (!isTauri) return always;
  return [
    ...always,
    defineDialog<{ file: string }>({
      id: "save-version",
      title: "Save version",
      keywords: "commit checkpoint snapshot версия сохранить",
      fields: [{ id: "name", label: "Version name", keywords: "название версии" }],
      prepare: async () => {
        const file = await ctx.ensureProjectFile();
        return file ? { file } : null;
      },
      render: ({ args, close }) => <SaveVersionDialog file={args.file} onSaved={ctx.setHint} onClose={close} />,
    }),
    defineDialog<{ needs: PluginNeed[] }>({
      id: "project-plugins",
      title: "Project plugins",
      keywords: "missing vst плагины проекта",
      prepare: async () => {
        const needs = await vcsApi.pluginNeeds();
        if (needs.some((n) => n.status !== "installed")) return { needs };
        ctx.setHint("Every plugin this project uses is installed");
        return null;
      },
      render: ({ args, close }) => <MissingPluginsDialog needs={args.needs} onInstalled={ctx.onPluginsInstalled} onClose={close} />,
    }),
    defineDialog<{ needs: PluginNeed[] }>({
      id: "plugin-catalog",
      title: "Get free plugins",
      keywords: "download vst synth скачать плагины",
      prepare: async () => ({ needs: await vcsApi.pluginCatalog() }),
      render: ({ args, close }) => (
        <MissingPluginsDialog
          catalog
          needs={args.needs}
          onInstalled={async () => {
            await ctx.onPluginsInstalled();
            await openDialog("plugin-catalog");
          }}
          onClose={close}
        />
      ),
    }),
    defineDialog({
      id: "plugin-folders",
      title: "Plugin folders",
      keywords: "vst path search папки плагинов",
      fields: [{ id: "add", label: "Add a plugin folder", keywords: "добавить папку" }],
      render: ({ close }) => <PluginFoldersDialog onScanned={ctx.onPluginFoldersScanned} onClose={close} />,
    }),
  ];
}
