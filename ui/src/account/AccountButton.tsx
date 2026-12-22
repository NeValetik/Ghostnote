import React from "react";
import { UserRound } from "lucide-react";
import { openDialog } from "../dialogs/dialogStore";
import { useAccount } from "./accountStore";
import { Avatar } from "./Avatar";

/** Title bar button: who is using Ghostnote. */
export const AccountButton: React.FC = () => {
  const { current } = useAccount();
  const label = current ? `Profile: ${current.name}` : "Profile";
  return (
    <button className="icon-btn" onClick={() => void openDialog("account")} title={label} aria-label={label}>
      {current ? <Avatar profile={current} size={18} /> : <UserRound size={14} />}
    </button>
  );
};
