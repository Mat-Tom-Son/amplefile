import type { HistoryRestorePreview } from "../components/panes/connectedFolderPanes";

const ideasNow = `# Kitchen refresh

Ideas for the spring kitchen refresh. Keep the layout; change the surfaces.

## Must-haves

- Deeper drawers beside the range
- Under-cabinet lighting on a dimmer
- A pull-out bin for recycling

## Finishes we like

| Area | First choice | Backup |
| --- | --- | --- |
| Cabinets | Sage green, flat panel | Warm white, shaker |
| Counters | Honed quartz | Butcher block |
| Backsplash | Zellige tile | Plain subway tile |

## Estimates

- **Fixed-price quote:** $38,400 with cabinetry included
- **Allowance quote:** $33,900 plus a $6,000 cabinetry allowance

> The allowance quote only wins if the cabinets come in under $4,500.

## Next steps

- [x] Compare the two estimates
- [ ] Ask for the cabinetry allowance in writing
- [ ] Pick a start date that avoids the Japan trip
`;

const weekendChecklist = `# Weekend checklist

## Saturday

- [ ] 9:00 Hardware store: drawer slides, dimmer switch
- [ ] 10:30 Measure the pantry wall for the recycling pull-out
- [ ] 1:00 Garden: plant the tomato starts from [the planting plan](Garden/planting-plan.pdf)
- [ ] 4:00 Call the contractor about the cabinetry allowance

## Sunday

- [ ] Morning off
- [ ] Price the backsplash tile at two shops
- [ ] Update [ideas.md](<Kitchen refresh/ideas.md>) with anything that changes the budget

Leave Sunday afternoon open; the Saturday list is already full.
`;

const itineraryNow = `# Japan trip: a relaxed week

Seven days, two bases, no more than one long train ride.

| Day | Base | Plan |
| --- | --- | --- |
| 1 | Tokyo | Arrive, check in, early dinner near the hotel |
| 2 | Tokyo | Yanaka and Ueno Park; nothing booked after 3 PM |
| 3 | Tokyo | Day trip to Kamakura |
| 4 | Kyoto | Shinkansen at 10:03; afternoon in Higashiyama |
| 5 | Kyoto | Fushimi Inari early, then a slow lunch |
| 6 | Kyoto | Arashiyama; tea in the afternoon |
| 7 | Kyoto | Pack, Nishiki Market, train to the airport |

## Booked

- Hotel in Tokyo, nights 1–3 (see \`Bookings/hotel.pdf\`)
- Kyoto ryokan, nights 4–6

## Still to decide

- Whether to swap Kamakura for Nikko
- A dinner reservation for the last night
`;

const gardenIdeas = `# Garden ideas

- Raised bed along the south fence
- Drip line on a timer
- Herbs by the back door
`;

/** Text the preview's file tabs show, by Connected Folder and path. Other files show their type icon. */
export function buildFixtureFileContents(homeId: string, tripId: string): Record<string, Record<string, string>> {
  return {
    [homeId]: { "Kitchen refresh/ideas.md": ideasNow, "Garden/ideas.md": gardenIdeas, "weekend checklist.md": weekendChecklist },
    [tripId]: { "itinerary.md": itineraryNow },
  };
}

/** Restore point previews used by the Worker's change receipt. */
export function buildFixtureRestorePoints(): Record<string, HistoryRestorePreview> {
  return {
    "cp-home-1": {
      checkpointId: "cp-home-1", scope: "full",
      restoreFiles: ["Kitchen refresh/ideas.md"],
      removePaths: ["weekend checklist.md"],
      moves: [{ fromPath: "Garden/planting-plan.pdf", toPath: "planting-plan.pdf" }],
      excludedPaths: [], uncoveredPaths: [], conflicts: [],
    },
    "cp-trip-1": {
      checkpointId: "cp-trip-1", scope: "full",
      restoreFiles: ["itinerary.md"], removePaths: [], moves: [],
      excludedPaths: [], uncoveredPaths: ["Bookings/hotel.pdf"], conflicts: [],
    },
  };
}
