# Moteur Y09-43D1-0040 — fiche d'usage et réglage Vref

Documentation du moteur pas-à-pas utilisé dans ce projet et procédure de réglage du courant sur un driver type DRV8825 (cf. `docs/driver.md`) ou A4988.

---

## 1. Identification du moteur

Sérigraphie relevée sur l'étiquette :

| Champ                | Valeur                                       |
|----------------------|----------------------------------------------|
| Référence            | **Y09-43D1-0040**                            |
| Fabricant            | Shimano Kenshi Co Ltd, China (probablement **Shinano Kenshi** — fabricant japonais de moteurs, marquage usine en Chine) |
| Angle de pas         | **1.8°/pas** → 200 pas/tour                  |
| Résistance bobine    | **2.7 Ω par phase**                          |
| Marquage additionnel | **13390G** (probable réf. lot ou couple en g·cm) |
| Datasheet officielle | non fournie                                  |

> Le format Y09-43D1 est compatible NEMA17 (flasque 42 × 42 mm) d'après les dimensions usuelles de cette série Shinano Kenshi.

### Caractéristiques estimées (faute de datasheet)

À partir de la résistance bobine de 2.7 Ω et de la convention industrielle pour les NEMA17 utilisés en mode chopper :

| Paramètre estimé           | Valeur prudente | Valeur typique pour 2.7 Ω |
|----------------------------|-----------------|----------------------------|
| Courant nominal / phase    | ~1.0 – 1.5 A    | 1.5 – 1.7 A                |
| Tension nominale (R × I)   | ~2.7 – 4 V      | DC bobine seule            |
| Tension d'alim driver VMOT | 12 – 24 V       | Pas-à-pas en chopper        |
| Inductance bobine          | inconnue (typ. 2 – 4 mH) |                  |

> ⚠️ **Sans datasheet, on ne dépasse pas 1.0 A par phase tant qu'on n'a pas vérifié la chauffe en fonctionnement réel.**

---

## 2. Identifier les bobines (sans datasheet)

Le moteur a **4 fils**. Il faut grouper les 2 fils d'une même bobine (paire **A**) et les 2 fils de l'autre (paire **B**) avant de câbler le DRV8825.

### Méthode au multimètre (ohmmètre)

1. Débrancher complètement le moteur.
2. Multimètre en mode résistance (calibre 200 Ω).
3. Tester chaque paire de fils :
   - Entre 2 fils de la **même bobine** : résistance de **~2.7 Ω** (la valeur étiquetée).
   - Entre 2 fils de **bobines différentes** : circuit ouvert (∞ ou OL).
4. Noter les 2 paires. Par exemple :
   - Rouge ↔ Bleu : 2.7 Ω → bobine **A** (A1 = Rouge, A2 = Bleu)
   - Vert ↔ Noir : 2.7 Ω → bobine **B** (B1 = Vert, B2 = Noir)
5. L'attribution A/B est arbitraire ; le sens (A1 vs A2) aussi. Si le moteur tourne dans le mauvais sens, **inverser les 2 fils d'une seule bobine** (ou inverser DIR dans le code).

### Si le moteur "vibre sans tourner"

Symptôme classique d'un mauvais appairage des bobines : intervertir un fil A avec un fil B. Refaire la mesure ohmmètre.

### Méthode "test à la main" (alternative)

1. Joindre 2 fils ensemble.
2. Tourner l'arbre du moteur à la main.
3. Si on sent une **résistance / accrochage** marqué : ces 2 fils appartiennent à la même bobine (court-circuité, freine par la FEM).
4. Si on tourne librement : ces 2 fils sont sur des bobines différentes.

---

## 3. Calcul du Vref pour le DRV8825

### Formule

`Vref = I_max / 2`  (Pololu/StepStick standard, résistances de shunt Rs = 0.1 Ω)

### Cibles recommandées pour ce moteur

| Cible courant / phase | Vref | Niveau de sécurité          |
|-----------------------|------|------------------------------|
| **0.7 A**             | 0.35 V | Très prudent — premier essai |
| **1.0 A**             | 0.50 V | Recommandé tant qu'on n'a pas mesuré la chauffe |
| **1.2 A**             | 0.60 V | OK si moteur tiède en fonctionnement continu |
| **1.5 A**             | 0.75 V | Maximum prudent sans datasheet |
| 2.0 A                 | 1.00 V | ⚠️ Risque thermique sans dissipateur DRV8825 et sans ventilation moteur |

> **Démarche conseillée** : commencer à **0.5 V (1 A)**, faire tourner 5 minutes, toucher le moteur. S'il est tiède (< 50 °C), on peut monter. S'il est brûlant ou que le DRV8825 chauffe trop, redescendre.

### Règle de chauffe

- Moteur **tiède (40–50 °C)** : OK, c'est normal pour un pas-à-pas en couple de maintien.
- Moteur **chaud (60–70 °C)** : limite haute, certains aimants néodymes commencent à se démagnétiser au-delà de 80 °C.
- Moteur **brûlant (> 70 °C)** : redescendre Vref immédiatement.
- DRV8825 **brûlant après 1 min** sans dissipateur : trop de courant, ou pas assez de refroidissement.

---

## 4. Procédure de réglage Vref (DRV8825)

### Matériel

- Multimètre en DC voltage (calibre 2 V).
- Tournevis **céramique ou plastique** (un tournevis métallique sur le potentiomètre avec VMOT branché peut **détruire le driver** par court-circuit).

### Étapes

1. **Tout débrancher.** Notamment VMOT (alim moteur 12–24 V) et le moteur lui-même.
2. Alimenter **uniquement la logique** : ESP32/Arduino branché en USB → 3.3 V ou 5 V sur VDD du driver.
3. Pointe **noire** du multimètre sur **GND** (n'importe quelle masse de la carte).
4. Pointe **rouge** sur la **vis métallique du potentiomètre** du DRV8825 (le petit pot bleu).
5. Lire la tension actuelle. La comparer à la cible (ex. 0.5 V pour 1 A).
6. Avec le tournevis céramique, tourner doucement :
   - **horaire** = courant augmente (Vref monte)
   - **anti-horaire** = courant diminue (Vref descend)
7. Ajuster par petites touches (≤ 1/8 de tour entre chaque mesure).
8. Une fois la valeur atteinte, retirer le multimètre.

### Contrôle après réglage (sécurisé)

1. Couper la logique (débrancher l'USB).
2. Brancher le moteur (4 fils A1/A2/B1/B2) au driver.
3. Brancher VMOT.
4. Rebrancher la logique.
5. Lancer le sketch et vérifier : couple correct, pas de bruit aigu anormal, pas de surchauffe à 5 min.

---

## 5. Ordre de mise sous tension / hors tension

### Mise sous tension (à respecter)

```
1. Tout est débranché.
2. Vérifier le câblage logique ESP32 ↔ DRV8825 (STEP, DIR, EN, MS1-3, RST, SLP, GND).
3. Vérifier la présence du condensateur 100 µF entre VMOT et GND, au plus près du DRV8825.
4. Brancher les 4 fils du moteur (A1/A2/B1/B2) sur le DRV8825 — driver HORS tension.
5. Brancher VMOT (alim moteur 12–24 V).               ← alim PUISSANCE en premier
6. Brancher l'ESP32 (USB ou alim 5 V).                ← LOGIQUE en dernier
7. Le sketch démarre, met EN=LOW, le moteur prend du couple.
```

### Mise hors tension (à respecter)

```
1. Débrancher la logique (USB / alim ESP32).
2. Couper VMOT (alim moteur).
3. Ensuite seulement, débrancher le moteur si nécessaire.
```

### Règles d'or

- ⛔ **Ne jamais brancher/débrancher le moteur** quand VMOT est sous tension. La FEM des bobines coupées claque les MOSFETs du pont en H du DRV8825.
- ⛔ **Ne jamais alimenter VMOT sans condensateur 100 µF** en place.
- ⛔ **Ne jamais toucher la vis du potentiomètre Vref** avec un tournevis métallique alors que VMOT est branché.
- ✅ Alim **moteur AVANT** la logique : évite que le translator du DRV8825 démarre dans un état indéfini.
- ✅ Au reset de l'ESP32, EN flotte → pull-up interne du module garde le driver désactivé → moteur sans couple, c'est sain.

---

## 6. Séquence de pilotage côté firmware

Ordre recommandé dans `setup()` (cohérent avec `arduino/test-moteur/test-moteur.ino`) :

```cpp
1. pinMode OUTPUT pour STEP, DIR, EN, RESET, SLEEP
2. digitalWrite(STEP, LOW)        // état repos propre
3. digitalWrite(RESET, HIGH)      // sortir du reset translator
4. digitalWrite(SLEEP, HIGH)      // réveiller la charge pump
5. delay(2)                       // ~1 ms requis pour la charge pump
6. digitalWrite(DIR, ...)         // choisir le sens AVANT d'activer
7. digitalWrite(EN, LOW)          // activer la sortie de courant
8. delay(1)                       // petit délai avant d'envoyer STEP
9. envoyer les impulsions STEP    // boucle de pas
```

### Pause vs arrêt complet

| Besoin                                     | Action                  | Conséquence                                    |
|--------------------------------------------|-------------------------|------------------------------------------------|
| Pause courte, garder la position électrique | `EN = HIGH`             | Bobines coupées, moteur libre, translator OK   |
| Reprise                                    | `EN = LOW`              | Couple retrouvé, on peut envoyer STEP          |
| Arrêt long, économie d'énergie             | `SLEEP = LOW`           | Tout coupé (charge pump, translator)           |
| Reprise depuis SLEEP                       | `SLEEP = HIGH` + delay(1) | Réveil charge pump avant tout STEP            |

---

## 7. Premier essai — checklist

- [ ] Bobines identifiées à l'ohmmètre, paires A/B notées (~2.7 Ω par paire)
- [ ] Câblage moteur ↔ DRV8825 fait moteur **hors tension**
- [ ] Condensateur 100 µF présent entre VMOT et GND
- [ ] Vref réglé à **0.5 V** (cible 1 A) — driver sans VMOT pendant la mesure
- [ ] Microstepping configuré (MS1/MS2/MS3 selon `docs/driver.md` — actuellement HHH = 1/32)
- [ ] Ordre de mise sous tension respecté : VMOT puis logique
- [ ] Sketch `test-moteur.ino` chargé
- [ ] Vérifier après 5 min : moteur tiède (pas brûlant), DRV8825 tiède
- [ ] Si le moteur vibre sans tourner → revoir l'appairage des bobines
- [ ] Si le sens est inversé → soit inverser DIR dans le code, soit intervertir 2 fils d'une seule bobine
