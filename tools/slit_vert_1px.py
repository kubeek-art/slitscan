import cv2
import numpy as np
import os
from datetime import datetime

input_dir = "models/output2"
files = sorted(os.listdir(input_dir))

# Lire première image
first = cv2.imread(os.path.join(input_dir, files[0]))
h, w, _ = first.shape

# Position de la coupe (centre)
slice_x = w // 2

# Image finale
result = np.zeros((h, len(files), 3), dtype=np.uint8)

for i, file in enumerate(reversed(files)):
    img = cv2.imread(os.path.join(input_dir, file))

    # Extraire colonne verticale
    column = img[:, (slice_x):(slice_x+1)]

    # Placer dans l'image finale
    result[:, (i):((i+1))] = column

date_du_jour = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
nom_fichier = f"outputs/output_vert_1px/slitscan_{date_du_jour}.png"
cv2.imwrite(nom_fichier, result)

print("Slit-scan généré !")