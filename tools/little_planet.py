import os
from datetime import datetime

import cv2
import numpy as np


def create_little_planet(
    input_file,
    output_dir=None,
    output_size=None,
    rotate_degrees=0,
    flip_vertical=True,
):
    if output_dir is None:
        output_dir = "outputs"

    if not os.path.isfile(input_file):
        raise FileNotFoundError(
            f"Input image not found: {input_file}\n"
            f"Current working directory: {os.getcwd()}\n"
            "Check that the path is correct, or use an absolute path."
        )

    img = cv2.imread(input_file)

    if img is None:
        raise ValueError(
            f"OpenCV could not read the image: {input_file}\n"
            "The file may be corrupted, empty, or in an unsupported format."
        )

    height, width = img.shape[:2]

    if output_size is None:
        output_size = min(width, height * 2)

    radius = output_size / 2
    center = radius

    y_indices, x_indices = np.indices((output_size, output_size), dtype=np.float32)

    x = x_indices - center
    y = y_indices - center

    distance = np.sqrt(x * x + y * y)
    angle = np.arctan2(y, x)

    angle = angle + np.deg2rad(rotate_degrees)
    angle = np.mod(angle, 2 * np.pi)

    map_x = angle / (2 * np.pi) * width

    normalized_radius = distance / radius
    normalized_radius = np.clip(normalized_radius, 0, 1)

    if flip_vertical:
        map_y = (1.0 - normalized_radius) * (height - 1)
    else:
        map_y = normalized_radius * (height - 1)

    map_x = map_x.astype(np.float32)
    map_y = map_y.astype(np.float32)

    little_planet = cv2.remap(
        img,
        map_x,
        map_y,
        interpolation=cv2.INTER_LINEAR,
        borderMode=cv2.BORDER_WRAP,
    )

    outside_circle = distance > radius
    little_planet[outside_circle] = 0

    os.makedirs(output_dir, exist_ok=True)

    date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
    filename = f"little_planet_{date_str}.jpg"
    output_path = os.path.join(output_dir, filename)

    success = cv2.imwrite(output_path, little_planet, [cv2.IMWRITE_JPEG_QUALITY, 100])

    if not success:
        raise IOError(f"Failed to write output image to: {output_path}")

    print(f"Little planet image saved to: {output_path}")
    return output_path


if __name__ == "__main__":
    # Paramètres de génération :
    #
    # output_size :
    #   Taille en pixels de l'image carrée finale.
    #   Exemple : output_size=3000 produit une image de 3000 x 3000 px.
    #   Plus la valeur est grande, meilleure est la résolution, mais plus le traitement est lourd.
    #
    # rotate_degrees :
    #   Rotation de l'image autour du centre, en degrés.
    #   Sert surtout à déplacer la jonction entre l'extrême gauche et l'extrême droite du panorama.
    #   Exemple : 0, 90, 180 ou 270.
    #
    # flip_vertical :
    #   Contrôle le sens vertical du panorama dans la projection polaire.
    #   True  : le bas du panorama est ramené vers le centre, effet "little planet" classique.
    #   False : le haut du panorama est ramené vers le centre, effet plutôt "tunnel" ou "sky planet".

    create_little_planet(
        "/media/workspace/projects/slitscan/outputs/slitscan_vertical_2026-06-13_16-53-25.jpg",
        "/media/workspace/projects/slitscan/outputs/",
        output_size=3000,
        rotate_degrees=180,
        flip_vertical=True,
    )


