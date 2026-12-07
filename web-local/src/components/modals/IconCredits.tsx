import { Disclosure } from "../../ui/Disclosure";

export function IconCredits() {
  return (
    <Disclosure className="icon-credits" label="Icon Credits">
      <ul className="icon-credits-list">
        <li>
          File type and folder icons come from{" "}
          <a href="https://github.com/vscode-icons/vscode-icons" target="_blank" rel="noreferrer">vscode-icons by Roberto Huertas and contributors</a>{" "}
          (<a href="https://github.com/vscode-icons/vscode-icons/blob/master/LICENSE" target="_blank" rel="noreferrer">MIT</a>),
          adapted for inline rendering with simplified paths.
        </li>
        <li>Chat header marks come from T3 Code, Lobe Icons, GitHub Octicons, and Pi under the MIT License.</li>
        <li>Brand names and marks belong to their respective owners; their use does not imply endorsement.</li>
        <li>These artwork licenses are separate from the MIT license for AmpleFile’s own code. The icons are provided without warranties under their respective licenses.</li>
      </ul>
    </Disclosure>
  );
}
