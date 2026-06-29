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
slice_y = h // 2
size = 1
# Image finale
result = np.zeros((len(files)*2*size,w, 3), dtype=np.uint8)

for i, file in enumerate(reversed(files)):
    img = cv2.imread(os.path.join(input_dir, file))

    # Extraire ligne
    row = img[(slice_y-size):(slice_y+(size)),:]

    # Placer dans l'image finale
    result[(2*size*i):(2*size*(i+1)),:] = row

date_du_jour = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
nom_fichier = f"outputs/output_hor/slitscan_{date_du_jour}.png"
cv2.imwrite(nom_fichier, result)

print("Slit-scan généré !")