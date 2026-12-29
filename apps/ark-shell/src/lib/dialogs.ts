import { invoke } from "@tauri-apps/api/core";

export async function pickDirectory(
  title = "Select Folder",
  initialDir?: string,
): Promise<string | null> {
  try {
    return await invoke<string | null>("pick_directory_dialog", {
      title,
      initialDir: initialDir || null,
    });
  } catch {
    return null;
  }
}

export async function pickOpenFile(
  title = "Select File",
  filterLabel = "Supported Files",
  extensions: string[] = [],
): Promise<string | null> {
  try {
    return await invoke<string | null>("pick_open_file_dialog", {
      title,
      filterLabel,
      extensions,
    });
  } catch {
    return null;
  }
}

export async function pickSaveFile(
  title = "Save File",
  defaultName = "ark-export.arkmicro",
  filterLabel = "ARK Micro Archive",
  extensions: string[] = ["arkmicro"],
): Promise<string | null> {
  try {
    return await invoke<string | null>("pick_save_file_dialog", {
      title,
      defaultName,
      filterLabel,
      extensions,
    });
  } catch {
    return null;
  }
}
