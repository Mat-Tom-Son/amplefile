// Regenerate the observed Settings and dialog copy using only the pinned Git tag.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const ts = require(process.env.TYPESCRIPT_COMPILER ?? "typescript");
const reference = process.argv[2];
if (!reference) throw new Error("Usage: node scripts/generate-settings-string-contract.mjs /path/to/amplefile");
const tag = "linux-0.4.1";
const read = (file) => execFileSync("git", ["-C", reference, "show", tag + ":" + file], { encoding: "utf8" });
const web = "web-local/src/";
const modals = web + "components/modals/";
const panes = web + "components/panes/";
const fm = web + "components/file-manager/";
const groups = {
  shell: [modals + "DesktopSettingsModal.tsx", modals + "AmpleFileLimitsPane.tsx", modals + "IconCredits.tsx"],
  appearance: [modals + "AppearanceSettingsPane.tsx"],
  folderAppearance: [modals + "ConnectedFolderAppearanceModal.tsx", modals + "CustomizeTextField.tsx"],
  providers: [panes + "AiProvidersPane.tsx"],
  models: [panes + "ModelDefaultsPane.tsx"],
  computer: [panes + "ComputerControlSetup.tsx"],
  search: [modals + "SearchSettingsPane.tsx", fm + "ConnectedFolderIndex.tsx"],
  automations: [modals + "AutomationsPane.tsx", modals + "AutomationDetails.tsx", "src/shared/automation-presentation.ts"],
  commandLine: [modals + "CommandLinePane.tsx"],
  fileManager: [modals + "FileManagerPane.tsx", "src/shared/linux-file-manager-settings.ts"],
  recentlyDeleted: [modals + "RecentlyDeletedPane.tsx"],
  shortcutKeys: [modals + "KeyboardShortcutsPane.tsx"],
  connectAi: [modals + "ConnectAiDialog.tsx", web + "components/onboarding/ConnectAi.tsx"],
  fileNames: [modals + "NewFolderModal.tsx", modals + "CreateConnectedFolderModal.tsx", modals + "TextInputModal.tsx", fm + "FileManagerView.tsx"],
  versionHistory: [modals + "FileVersionHistoryModal.tsx"],
  delete: [fm + "useFileChanges.ts"],
  conflict: [fm + "ConflictDialog.tsx"],
  goToFolder: [fm + "GoToFolderSheet.tsx"],
};
const visible = new Set([
  "action", "alt", "aria-label", "aria-description", "body", "caption", "confirmLabel",
  "description", "detail", "heading", "hint", "initialValue", "label", "message",
  "placeholder", "text", "title", "tooltip",
]);
const structural = new Set([
  "button", "submit", "text", "number", "password", "checkbox", "radio", "status",
  "region", "dialog", "radiogroup", "tablist", "tab", "tabpanel", "option",
  "listbox", "combobox", "presentation", "alert", "search", "off", "polite",
  "primary", "danger", "info", "button", "boolean", "function", "object", "string",
  "POST", "GET", "PUT", "PATCH", "DELETE", "ESC", "MIT", "SVG",
]);

function normalize(text) {
  return text.replaceAll(/\s+/g, " ").replaceAll("&apos;", "'").replaceAll("&quot;", '"').trim();
}
function template(node) {
  return node.head.text + node.templateSpans.map(span => "{}" + span.literal.text).join("");
}
function declarations(source, name) {
  let declaration;
  function walk(node) {
    if ((ts.isVariableDeclaration(node) || ts.isFunctionDeclaration(node)) && node.name?.getText(source) === name) {
      declaration = node;
    } else {
      ts.forEachChild(node, walk);
    }
  }
  walk(source);
  return declaration;
}
const contractPath = web + "ui-contract.ts";
const contract = ts.createSourceFile(contractPath, read(contractPath), ts.ScriptTarget.Latest, true);
const result = { tag, groups: {} };
for (const [group, files] of Object.entries(groups)) {
  const strings = new Map();
  for (const file of files) {
    const source = ts.createSourceFile(file, read(file), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const imports = new Map();
    for (const statement of source.statements) {
      if (!ts.isImportDeclaration(statement) || !statement.moduleSpecifier.text?.endsWith("/ui-contract")) continue;
      const names = statement.importClause?.namedBindings;
      if (names && ts.isNamedImports(names)) {
        for (const name of names.elements) imports.set(name.name.text, name.propertyName?.text ?? name.name.text);
      }
    }
    function add(raw, node, owner, explicit) {
      const text = normalize(raw);
      const prose = /[a-z]{2,}/i.test(text) && (/[\s…!?]/.test(text) || /^[A-Z][a-z]+$/.test(text));
      if (!/[\p{L}]/u.test(text) || structural.has(text) || /^(?:[/#]|https?:\/\/|\(max-width:|\[role=)/.test(text)
          || /^(?:[\w:/.-]+:)+[\w:/.-]+$/.test(text) || !explicit && !prose) return;
      const location = { file: owner.fileName, line: owner.getLineAndCharacterOfPosition(node.getStart(owner)).line + 1 };
      const list = strings.get(text) ?? [];
      if (!list.some(entry => entry.file === location.file && entry.line === location.line)) list.push(location);
      strings.set(text, list);
    }
    function walk(node, owner, context = false) {
      if (ts.isJsxElement(node) && node.children.some(ts.isJsxText)
          && node.children.every(child => ts.isJsxText(child)
            || ts.isJsxExpression(child) && child.expression
              && !ts.isConditionalExpression(child.expression)
              && !ts.isJsxElement(child.expression))) {
        const copy = node.children.map(child => {
          if (ts.isJsxText(child)) return child.getFullText(owner);
          const expression = child.expression;
          if (ts.isStringLiteral(expression) || ts.isNoSubstitutionTemplateLiteral(expression)) return expression.text;
          if (ts.isTemplateExpression(expression)) return template(expression);
          return "{}";
        }).join("");
        add(copy, node, owner, true);
        walk(node.openingElement, owner);
        for (const child of node.children) {
          if (ts.isJsxExpression(child)) ts.forEachChild(child, nested => {
            if (!ts.isStringLiteral(nested) && !ts.isTemplateExpression(nested)) walk(nested, owner);
          });
        }
        return;
      }
      const slot = ts.isJsxAttribute(node) ? node.name.getText(owner) : ts.isPropertyAssignment(node) ? node.name.getText(owner).replaceAll(/["']/g, "") : null;
      if (slot === "type" || slot === "className" || slot === "id" || slot === "key" || slot === "role" || slot?.startsWith("data-")) return;
      if (ts.isImportDeclaration(node) || ts.isTypeNode(node) || ts.isJsxOpeningElement(node) && owner.fileName.endsWith("FileManagerView.tsx")) return;
      const explicit = context || visible.has(slot);
      if (ts.isJsxText(node)) add(node.getText(owner), node, owner, true);
      if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
        if (!ts.isBinaryExpression(node.parent) || node.parent.operatorToken.kind === ts.SyntaxKind.PlusToken) {
          add(node.text, node, owner, explicit);
        }
        return;
      }
      if (ts.isTemplateExpression(node)) {
        add(template(node), node, owner, explicit);
        // Branches in interpolations can have their own displayed copy.
        for (const span of node.templateSpans) walk(span.expression, owner);
        return;
      }
      if (owner === source && ts.isPropertyAccessExpression(node) && ts.isIdentifier(node.expression)) {
        const exported = imports.get(node.expression.text);
        if (exported) {
          const declaration = declarations(contract, exported);
          if (declaration?.initializer) {
            let value = declaration.initializer;
            if (ts.isAsExpression(value)) value = value.expression;
            if (ts.isObjectLiteralExpression(value)) {
              const prop = value.properties.find(p => p.name?.getText(contract) === node.name.text);
              if (prop && ts.isPropertyAssignment(prop)) walk(prop.initializer, contract, true);
            }
          }
        }
      } else if (owner === source && ts.isCallExpression(node) && ts.isIdentifier(node.expression)) {
        const exported = imports.get(node.expression.text);
        const declaration = exported && declarations(contract, exported);
        if (declaration?.body) walk(declaration.body, contract);
      }
      ts.forEachChild(node, child => walk(child, owner, explicit));
    }
    if (group === "delete") {
      function deletionCopy(node) {
        if (ts.isPropertyAccessExpression(node) && ts.isIdentifier(node.expression)
            && ["deleteFolderConfirm", "deleteSelectionConfirm"].includes(node.expression.text)) {
          walk(node, source);
        } else {
          ts.forEachChild(node, deletionCopy);
        }
      }
      deletionCopy(source);
    } else if (file.endsWith("FileManagerView.tsx")) {
      function nameForms(node) {
        if (ts.isJsxSelfClosingElement(node) && node.tagName.getText(source) === "TextInputModal") {
          const title = node.attributes.properties.find(a => ts.isJsxAttribute(a) && a.name.getText(source) === "title");
          if (title?.initializer?.text !== "Rename Chat") walk(node, source);
        } else {
          ts.forEachChild(node, nameForms);
        }
      }
      nameForms(source);
    } else {
      walk(source, source);
    }
  }
  result.groups[group] = Array.from(strings, ([text, locations]) => ({ text, locations })).sort((a, b) => a.text.localeCompare(b.text, "en"));
}
const output = fileURLToPath(new URL("../benchmarks/native/product-parity/settings/release-strings.json", import.meta.url));
writeFileSync(output, JSON.stringify(result, null, 2) + "\n");
