/**
 * Reference texts for judging how strong a match by meaning is
 * (docs/index-and-recall.md, "Ranked results").
 *
 * With this model even unrelated texts score a cosine of about 0.5, and where
 * that baseline sits moves with the query (a question full of common words
 * sits higher than a rare name). So a hit's cosine is read against the same
 * query's cosines to these texts: a fixed set of short, hand-written
 * sentences on everyday subjects in several languages that no folder is
 * likely to be about. How many standard deviations a hit stands above them is
 * a function of the query and the hit alone, so it means the same thing in
 * every Connected Folder, large or small, and hits from several folders can be
 * merged by it.
 *
 * The embedder embeds them once per run of the app, after its first
 * self-test passes.
 */
export const embedderCalibrationTexts: readonly string[] = [
  "The bus to the airport leaves every twenty minutes from the main square.",
  "Our neighbour's apple tree dropped half its fruit in the storm last night.",
  "Remember to defrost the freezer before the new shelves are delivered.",
  "The choir rehearses on Tuesday evenings in the hall behind the church.",
  "A good pair of walking boots should be worn in before a long hike.",
  "The museum's new wing shows pottery from the Bronze Age.",
  "Tickets for the final concert of the season sold out in an hour.",
  "The lighthouse keeper's cottage is now a small café for walkers.",
  "He learned to juggle three balls during the long winter holidays.",
  "The bakery on the corner sells rye bread only on Saturdays.",
  "Swimming lessons for adults start again after the summer break.",
  "The old railway bridge was painted green to match the park railings.",
  "A heron stood motionless in the shallow water by the reeds.",
  "The chess club meets in the library on the first Monday of each month.",
  "Moss grows on the north side of the stone wall behind the barn.",
  "She knitted a striped scarf for each of her five grandchildren.",
  "La biblioteca del barrio abre los domingos por la mañana.",
  "El tren de la costa tarda casi tres horas en llegar al puerto.",
  "Le marché du samedi vend des fromages de toute la région.",
  "Les enfants ont construit une cabane au fond du jardin.",
  "Im Sommer fährt die Fähre stündlich zur kleinen Insel hinüber.",
  "Der Chor singt am Sonntag in der alten Dorfkirche.",
  "Il gelato al pistacchio è finito prima di mezzogiorno.",
  "O farol da praia foi pintado de branco e vermelho.",
  "De fietsenmaker op de hoek repareert ook kinderwagens.",
  "Zimą jezioro zamarza i dzieci jeżdżą na łyżwach.",
  "Летом мы ездим на дачу и собираем ягоды в лесу.",
  "公園の桜は四月の初めに満開になります。",
  "图书馆周末开放到晚上八点。",
  "주말에는 시장에서 신선한 과일을 판다.",
  "يذهب الصيادون إلى البحر قبل شروق الشمس.",
  "गाँव के मेले में हर साल हाथी की सवारी होती है।",
];
