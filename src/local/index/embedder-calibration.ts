/**
 * Reference texts for judging how strong a match by meaning is
 * (docs/index-and-recall.md, "Ranked results").
 *
 * With this model even unrelated texts score a cosine of about 0.5, and where
 * that baseline sits moves with the query (a question full of common words
 * sits higher than a rare name). So a hit's cosine is read against the same
 * query's cosines to fixed texts that no folder is likely to be about. How
 * many standard deviations a hit stands above them is a function of the query
 * and the hit alone, so it means the same thing in every Connected Folder,
 * large or small, and hits from several folders can be merged by it.
 *
 * Two sets, embedded together once per run of the app, after the first
 * self-test passes (`embedderReferenceTexts`, ranking set first):
 *
 * - `embedderRankingReferenceTexts`, short sentences on everyday subjects in
 *   several languages, weigh each semantic rank.
 * - All of them, with `embedderStrengthReferenceTexts` (text that is not
 *   prose, and prose in further languages), decide whether a hit is strong. A
 *   query that is not prose (a hash, an emoji, a year) sits far from prose
 *   references alone, so an ordinary chunk stood out against them and was
 *   called strong; against these it does not. They are kept out of the
 *   weighting, where they moved the ranking of prose queries.
 */
export const embedderRankingReferenceTexts: readonly string[] = [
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

/** Text that is not prose, and prose in further languages, on subjects no folder is likely to be about. */
export const embedderStrengthReferenceTexts: readonly string[] = [
  "for (let i = 0; i < pixels.length; i += 4) pixels[i + 3] = 255;",
  "sha256 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
  "3.14159 2.71828 1.41421 1.73205 0.57721 1.61803",
  "XK_KP_Enter VK_NUMPAD7 KEY_F13 BTN_TRIGGER_HAPPY4",
  "- glue stick\n- crepe paper\n- pipe cleaners\n- googly eyes",
  "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
  "🌵🦔🎈🧁🚲🪁",
  "https://tiles.example.net/z/14/8192/5461.png",
  "[2019-03-07 04:12:55] WARN fan2 rpm below threshold (812)",
  "lat,lon,depth_m 51.4772,-0.0015,12.5 51.4801,-0.0102,9.0",
  "colour=teal; shape=hexagon; size=XL; qty=0",
  "C8H10N4O2 194.19 g/mol, mp 235 °C",
  "1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6",
  "Am F C G | Am F C E7 | Dm G C",
  "U29tZSBiYXNlNjQgdGV4dCBoZXJl",
  "zqv jkx wpf ghl mbt",
  "Kış aylarında köyün yolu karla kapanır.",
  "Fyren på udden tänds varje kväll vid skymningen.",
  "Ο φούρνος του χωριού ψήνει ψωμί κάθε πρωί.",
  "בשוק של יום שישי מוכרים פרחים ופירות.",
  "ตลาดน้ำเปิดทุกเช้าวันเสาร์และอาทิตย์",
  "Người bán hoa đạp xe qua cầu mỗi sáng.",
  "Nelayan pulang dari laut sebelum matahari terbenam.",
  "Na podzim padá listí z kaštanů v parku.",
];

/** Every reference text, the ranking set first: what the embedder embeds and `calibration()` returns, in this order. */
export const embedderReferenceTexts: readonly string[] = [...embedderRankingReferenceTexts, ...embedderStrengthReferenceTexts];
/** How many of `calibration()`'s vectors, from the first, weigh semantic ranks. */
export const embedderRankingReferenceCount = embedderRankingReferenceTexts.length;
