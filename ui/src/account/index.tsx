import { defineDialog, type DialogDef } from "../dialogs/dialogStore";
import { AccountDialog } from "./AccountDialog";

export { AccountButton } from "./AccountButton";
export { useAccount } from "./accountStore";
export type { AccountProvider, Profile } from "./provider";

export const accountDialogs: DialogDef[] = [
  defineDialog({
    id: "account",
    title: "Profile",
    keywords: "account user sign in author login аккаунт профиль пользователь вход автор",
    // Only fields that are there in every state are listed.
    render: ({ close }) => <AccountDialog close={close} />,
  }),
];
