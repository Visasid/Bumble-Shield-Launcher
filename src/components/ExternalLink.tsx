import type { ComponentProps } from "react";
import { openInBrowser } from "../portal";

interface ExternalLinkProps extends ComponentProps<"a"> {
  onErrorOpening: () => void;
}

export function ExternalLink({ onErrorOpening, children, ...props }: ExternalLinkProps) {
  return (
    <a
      {...props}
      target="_blank"
      rel="noreferrer"
      onClick={(event) => void openInBrowser(event).catch(onErrorOpening)}
    >
      {children}
    </a>
  );
}
