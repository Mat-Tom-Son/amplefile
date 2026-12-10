"""Exercise the toolbar entry, file table, color picker and saved Chat disclosures."""
from gi.repository import GLib
from PIL import Image, ImageChops

from atspi import accessible, get, wait

FEATURE_STATES = (
    "toolbar-search", "toolbar-search-focused", "toolbar-search-query",
    "file-table", "custom-color", "custom-color-open",
    "older-chat", "older-chat-steps",
)


def activate(element):
    node = accessible(element)
    try:
        action = node.queryAction()
        if action.nActions and action.doAction(0):
            return
    except NotImplementedError as error:
        raise RuntimeError(f"No AT-SPI action for {element.name!r}") from error
    raise RuntimeError(f"Could not activate {element.name!r} through AT-SPI")


def toolbar_search(journey):
    journey.standard()
    label = "Search Project Notes"
    results = "Search results"
    center = (220, 1120)
    listing = "Project Notes contents"
    idle = journey.find(label, "entry", center)
    if idle.focused or get(journey.rows(), "Clear search"):
        raise RuntimeError("The idle Search field had focus or a clear button")
    if idle.box[2:] != (34, 32):
        raise RuntimeError(f"The idle Search entry had a {idle.box[2:]} hit target")
    journey.capture("toolbar-search", label)

    journey.click(label, "entry", center)
    focused = wait("Search to expand in place", lambda: next(
        (row for row in get(journey.rows(), label, "entry", center)
         if row.focused and row.box[1] == idle.box[1] and row.box[2] > idle.box[2] * 2),
        None))
    if journey.find(listing, "table", center).box[1] <= focused.box[1]:
        raise RuntimeError("The Search entry was not above the file table")
    journey.capture("toolbar-search-focused", label)

    journey.type("Field Budget")
    journey.find(results, x=center)
    journey.find(r".*Field Budget\.xlsx.*", x=center)
    journey.capture("toolbar-search-query", results, "Clear search")
    if get(journey.rows(), "Icons|List", "toggle button", center):
        raise RuntimeError("The file view switch was offered during Search")

    journey.key("ctrl+f")
    journey.type("Meeting Notes")
    journey.find(r".*Meeting Notes\.txt.*", x=center)
    if get(journey.rows(), r".*Field Budget\.xlsx.*", x=center):
        raise RuntimeError("Ctrl+F did not select the previous query")
    activate(journey.find("Clear search", "button", center))
    wait("Clear search to restore the folder and keep an empty entry focused", lambda:
         get(journey.rows(), listing, "table", center) and any(
             row.focused and not row.text
             for row in get(journey.rows(detailed=True), label, "entry", center)))
    journey.type("Field Budget")
    journey.find(results, x=center)
    journey.find(r".*Field Budget\.xlsx.*", x=center)
    journey.key("Down")
    wait("Down to select a Search result", lambda: any(row.selected
         for row in get(journey.rows(), r".*Field Budget\.xlsx.*", x=center)))
    journey.key("Escape")
    # 0.4.1 clears with Escape from the field. Return to it if focus is in results.
    if get(journey.rows(), results, x=center):
        journey.key("ctrl+f", "Escape")
    wait("Escape to restore focus to the file table", lambda:
         any(row.focused for row in get(journey.rows(), listing, "table", center)))
    if get(journey.rows(), "Clear search"):
        raise RuntimeError("Escape left a query in the toolbar")

    journey.key("ctrl+f")
    journey.type("Drafts")
    journey.find(r"Drafts(?: .*|$)", "table row|list item", center)
    journey.key("Down", "Return")
    journey.find("Drafts contents", "table", center)

    journey.place("Trash")
    journey.find("Search Trash", "entry", center)
    old_sketch = r".*Old Sketch\.txt.*"
    journey.find(old_sketch, x=center)
    journey.key("ctrl+f")
    journey.type("nonexistent")
    wait("Trash search to filter out the file", lambda: not get(journey.rows(), old_sketch, x=center))
    activate(journey.find("Clear search", "button", center))
    journey.find(old_sketch, x=center)
    journey.key("Escape")


def file_table(journey):
    journey.standard()
    journey.view("List")
    table = journey.find("Project Notes contents", "table")
    descendants = [element for element in journey.rows()
                   if element.path[:len(table.path)] == table.path]
    headers = [element for element in descendants if element.role == "column header"]
    if [header.name for header in headers] != ["Name", "Date Modified", "Size", "Kind"]:
        raise RuntimeError(f"The file table columns were {[header.name for header in headers]}")
    if len({header.path[:-1] for header in headers}) != 1 or not any(
            element.path == headers[0].path[:-1] and element.role == "table row"
            for element in descendants):
        raise RuntimeError("The column headers did not belong to a table row")
    file = journey.find(r"Field Budget\.xlsx", "table cell")
    rows = [element for element in descendants
            if element.path == file.path[:-1] and element.role == "table row"]
    if len(rows) != 1 or sum(element.path[:-1] == rows[0].path and element.role == "table cell"
                             for element in descendants) != 4:
        raise RuntimeError("The file row did not expose four cells")
    journey.select(r"Field Budget\.xlsx")
    wait("table-row selection", lambda: any(element.path == rows[0].path and element.selected
                                            for element in journey.rows()))

    def sizes():
        small = journey.find(r"Meeting Notes\.txt", "table cell")
        large = journey.find(r"Field Budget\.xlsx", "table cell")
        return small.box[1] < large.box[1]

    wait("Name order to put Field Budget before Meeting Notes", lambda: not sizes())
    activate(journey.find("Size", "column header"))
    if journey.build == "rust":
        wait("Size column to announce descending sort", lambda: any(
            header.description == "Descending"
            for header in get(journey.rows(detailed=True), "Size", "column header")))
    wait("largest file first", lambda: not sizes())
    activate(journey.find("Size", "column header"))
    wait("ascending Size to put the smaller file first", sizes)
    journey.capture("file-table", "Project Notes contents", "Size")


def custom_color(journey):
    journey.customize()
    trigger = journey.find("Choose Connected Folder Color", "button|color chooser")
    journey.capture("custom-color", "Choose Connected Folder Color")
    before_path = journey.output / "custom-color.png"
    activate(trigger)
    journey.capture("custom-color-open")
    after_path = journey.output / "custom-color-open.png"
    if before_path.is_file() and after_path.is_file():
        with Image.open(before_path) as before, Image.open(after_path) as after:
            diff = ImageChops.difference(before.convert("RGB"), after.convert("RGB"))
            box = diff.getbbox()
            if not box or box[2] - box[0] < 120 or box[3] - box[1] < 100:
                raise RuntimeError("Activating the color trigger did not open a picker")
    journey.key("Escape")
    close = get(journey.rows(), "Close Customize Connected Folder", "button")
    if close:
        activate(close[0])
    wait("Customize to close", lambda: not get(journey.rows(), "Customize Connected Folder", "dialog"))


def older_chat(journey):
    journey.connected()
    journey.click(r"(?!Actions for).*Review the Field Notes and Prepare a Long Summary.*",
                  "button|list item|tree item", (0, 228))
    journey.find(".*Both plots recorded the same oak species.*")
    label = r"Read Field notes\.txt"
    thought = r"Thought Compare the plot notes side by side\."
    filename = r"Field notes\.txt"
    panel = (1000, 1440)
    collapsed = journey.find(label, "button", panel)
    if collapsed.expanded is not False or get(journey.rows(), thought + "|" + filename, "button", panel):
        raise RuntimeError("The historical group did not start folded")
    journey.capture("older-chat", label)
    if journey.captured("older-chat"):
        copies = get(journey.rows(), "Copy Message", "button", panel)
        if len(copies) != 2:
            raise RuntimeError(f"Expected a Copy Message button for both saved messages, found {len(copies)}")
        activate(min(copies, key=lambda copy: copy.box[1]))
        journey.find("Copied Message", "button", panel)
    activate(collapsed)
    wait("the historical group to expand", lambda: journey.find(label, "button", panel).expanded)
    thought_step = journey.find(thought, "button", panel)
    link = journey.find(filename, "button", panel)
    if thought_step.box[1] >= link.box[1]:
        raise RuntimeError("The saved work steps changed order")
    journey.capture("older-chat-steps", thought, filename)
    activate(thought_step)
    wait("the saved thought detail to become visible",
         lambda: any("Check the sample totals." in (row.name + row.text)
                     for row in journey.rows(detailed=True) if row.showing))
    activate(journey.find(label, "button", panel))
    wait("the folded steps to leave the accessibility tree",
         lambda: not get(journey.rows(), filename, "button", panel))


def feature_states(journey):
    failures = []
    for states, run in (
        (FEATURE_STATES[:3], toolbar_search), (("file-table",), file_table),
        (("custom-color", "custom-color-open"), custom_color),
        (("older-chat", "older-chat-steps"), older_chat),
    ):
        if not journey.only or journey.only.intersection(states):
            try:
                run(journey)
            except (RuntimeError, GLib.Error) as error:
                journey.failure(states[0], error)
                failures.append(states[0])
    if failures:
        raise RuntimeError(f"Feature assertions failed in {', '.join(failures)}")
