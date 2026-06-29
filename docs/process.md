# Slitscan & Average Process Documentation

This document explains the technical concepts and artistic processes behind the tools in this project. Using visual aids, we'll dive into how slitscans are generated and how pixel averaging creates unique composite images.


## 0. Chronography
https://www.grumbach-photography.fr/la-chronophotographie/


## 1. The Slitscan Principle

A **slitscan** is a photographic and cinematographic technique where a narrow slit is moved across the film or a digital sensor, or where a static slit captures a subject moving past it over time. In our digital implementation, we extract a slice of pixels from each frame of a video sequence and arrange them side-by-side (or top-to-bottom) to create a single image.

https://www.alkeria.com/products/necta-series

![Necta Slitscan](images/Triple_dead-heat.jpg)


![Slitscan Concept](images/slitscan1s.jpg)

### Static vs. Moving Slice

#### Static Slice (Standard Slitscan)
By default, `slitscan.py` takes a slice from the same position in every frame (usually the center). This captures the movement of objects passing through that specific point in space over time.

- **Vertical Mode**: Captures a vertical column of pixels. The resulting image's width represents time. ![Diagram 2](images/diagram2s.png)
- **Horizontal Mode**: Captures a horizontal row of pixels. The resulting image's height represents time. ![Diagram 1](images/diagram1s.png)



#### Moving Slice
Using the `--pos` and `--pos_end` arguments, you can move the "slit" across the frame during the sequence. This creates a transformation of the spatial layout, often resulting in surreal distortions.



![Diagram 3](images/diagram3s.png)

## 2. Artistic Effects and Real-world Analogs

### The Rolling Shutter Effect
The digital slitscan is closely related to the "Rolling Shutter" effect found in many CMOS sensors, where the image is captured line by line rather than all at once. This can lead to distortions of fast-moving objects, like propellers or passing trains.

![Roller Shutter Example](images/roller_shutter.jpg)

Our scripts allow you to intentionally recreate and exaggerate this effect for artistic purposes.

![Example 1](images/example1s.png)

## 3. Pixel Averaging (Long Exposure Simulation)

The `average.py` script uses statistical operations to combine multiple frames into one. This simulates long-exposure photography or creates "ghostly" composites.



### Modes of Averaging:

- **Mean (`--mode mean`)**: Calculates the mathematical average of all pixels. This creates a smooth, motion-blurred look similar to a traditional long exposure.
- **Median (`--mode median`)**: Picks the middle value for each pixel across all frames. It is exceptionally good at removing moving objects (like people walking through a scene) to reveal the static background.
- **Max (`--mode max`)**: Keeps the brightest pixel value. This is the classic technique for creating "star trails" or capturing the path of light sources.
- **Min (`--mode min`)**: Keeps the darkest pixel value. This can be used to emphasize shadows or dark moving objects against a bright background.

## 4. Workflow Overview

1. **Extraction**: Convert your video source into individual frames using `video/convert2img.py`.
2. **Analysis**: Decide on the "slit" position or the averaging mode based on the movement in your footage.
3. **Generation**: Run `slitscan.py` or `average.py` with your chosen parameters.
4. **Iteration**: Use the `--iterations` flag in `slitscan.py` to repeat sequences for patterns.

## 5. References

https://daniel.lawrence.lu/blog/2025-09-21-line-scan-camera-image-processing/
https://trains.jo-m.ch/#/trains/list
https://paulbourke.net/miscellaneous/slitscan/
