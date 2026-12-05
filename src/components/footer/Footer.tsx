import React from "react";

import ModelSelector from "../model-selector";
import UpdateChecker from "../update-checker";
import TranscriptionStatus from "./TranscriptionStatus";
import { VersionLabel } from "../settings/VersionLabel";

interface FooterProps {
  onShowHistory: () => void;
}

const Footer: React.FC<FooterProps> = ({ onShowHistory }) => {
  return (
    <div className="w-full border-t border-line pt-3">
      <div className="flex justify-between items-center text-xs px-4 pb-3 text-ink-2">
        <div className="flex items-center gap-4">
          <ModelSelector />
          <TranscriptionStatus onShowHistory={onShowHistory} />
        </div>

        {/* Update Status */}
        <div className="flex items-center gap-1">
          <UpdateChecker />
          <span>•</span>
          <VersionLabel />
        </div>
      </div>
    </div>
  );
};

export default Footer;
