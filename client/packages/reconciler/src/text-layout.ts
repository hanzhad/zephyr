export type FontWeight = 400 | 600 | 700;

export type TextWidthMeasurer = (
  text: string,
  fontSize: number,
  fontWeight: FontWeight
) => number;

export function defaultMeasureTextWidth(
  text: string,
  fontSize: number,
  fontWeight: FontWeight
): number {
  if (!text) {
    return 0;
  }
  const weightScale = fontWeight >= 700 ? 1.06 : fontWeight >= 600 ? 1.03 : 1.0;
  let units = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === ' ' || ch === '\t') {
      units += 0.28;
    } else if ('ijlI.,:;\'!|'.includes(ch)) {
      units += 0.3;
    } else if ('mwMWЖШЩЮФ@'.includes(ch)) {
      units += 0.78;
    } else if (ch >= 'A' && ch <= 'Z') {
      units += 0.62;
    } else if (ch >= 'А' && ch <= 'Я') {
      units += 0.64;
    } else {
      units += 0.55;
    }
  }
  return units * fontSize * weightScale;
}

export function computeLineHeight(fontSize: number): number {
  return Math.ceil(fontSize * 1.3);
}

function ellipsizeLine(
  line: string,
  maxWidth: number,
  fontSize: number,
  fontWeight: FontWeight,
  measureWidth: TextWidthMeasurer
): string {
  const ellipsis = '…';
  if (!Number.isFinite(maxWidth) || maxWidth <= 0) {
    return ellipsis;
  }

  let candidate = line.trimEnd();
  while (
    candidate.length > 0 &&
    measureWidth(`${candidate}${ellipsis}`, fontSize, fontWeight) > maxWidth
  ) {
    candidate = candidate.slice(0, -1).trimEnd();
  }
  return `${candidate}${ellipsis}`;
}

export function layoutTextLines(
  text: string,
  maxWidth: number,
  maxLines: number,
  fontSize: number,
  fontWeight: FontWeight,
  measureWidth: TextWidthMeasurer = defaultMeasureTextWidth
): string[] {
  if (!text) {
    return [];
  }

  const normalizedLimit = maxLines > 0 ? Math.floor(maxLines) : 0;
  const paragraphs = text.split(/\r?\n/);

  if (!Number.isFinite(maxWidth) || maxWidth <= 0) {
    if (normalizedLimit > 0 && paragraphs.length > normalizedLimit) {
      const sliced = paragraphs.slice(0, normalizedLimit);
      sliced[normalizedLimit - 1] = `${sliced[normalizedLimit - 1]}…`;
      return sliced;
    }
    return paragraphs;
  }

  const lines: string[] = [];
  let truncated = false;

  for (let p = 0; p < paragraphs.length; p += 1) {
    const paragraph = paragraphs[p];
    if (paragraph.length === 0) {
      if (normalizedLimit > 0 && lines.length >= normalizedLimit) {
        truncated = true;
        break;
      }
      lines.push('');
      continue;
    }

    const tokens = paragraph.match(/\S+\s*|\s+/g) ?? [paragraph];
    let currentLine = '';

    for (let t = 0; t < tokens.length; t += 1) {
      const token = tokens[t];
      const trimmedToken = token.trimEnd();
      const testWithSpace = currentLine + token;
      const testTrimmed = currentLine + trimmedToken;

      if (
        currentLine.length === 0 ||
        measureWidth(testTrimmed, fontSize, fontWeight) <= maxWidth
      ) {
        if (
          currentLine.length === 0 &&
          measureWidth(trimmedToken, fontSize, fontWeight) > maxWidth
        ) {
          // Single token wider than maxWidth: break by characters
          let chunk = '';
          for (let c = 0; c < trimmedToken.length; c += 1) {
            const nextChunk = chunk + trimmedToken[c];
            if (
              chunk.length > 0 &&
              measureWidth(nextChunk, fontSize, fontWeight) > maxWidth
            ) {
              if (normalizedLimit > 0 && lines.length + 1 >= normalizedLimit) {
                lines.push(chunk);
                truncated = true;
                break;
              }
              lines.push(chunk);
              chunk = trimmedToken[c];
            } else {
              chunk = nextChunk;
            }
          }
          if (truncated) {
            break;
          }
          currentLine = chunk + token.slice(trimmedToken.length);
        } else {
          currentLine =
            measureWidth(testWithSpace, fontSize, fontWeight) <= maxWidth
              ? testWithSpace
              : testTrimmed;
        }
      } else {
        if (normalizedLimit > 0 && lines.length + 1 >= normalizedLimit) {
          lines.push(currentLine.trimEnd());
          truncated = true;
          break;
        }
        lines.push(currentLine.trimEnd());
        const freshToken = token.trimStart();
        const freshTrimmed = freshToken.trimEnd();
        if (measureWidth(freshTrimmed, fontSize, fontWeight) > maxWidth) {
          let chunk = '';
          for (let c = 0; c < freshTrimmed.length; c += 1) {
            const nextChunk = chunk + freshTrimmed[c];
            if (
              chunk.length > 0 &&
              measureWidth(nextChunk, fontSize, fontWeight) > maxWidth
            ) {
              if (normalizedLimit > 0 && lines.length + 1 >= normalizedLimit) {
                lines.push(chunk);
                truncated = true;
                break;
              }
              lines.push(chunk);
              chunk = freshTrimmed[c];
            } else {
              chunk = nextChunk;
            }
          }
          if (truncated) {
            currentLine = '';
            break;
          }
          currentLine = chunk + freshToken.slice(freshTrimmed.length);
        } else {
          currentLine = freshToken;
        }
      }
    }

    if (truncated) {
      break;
    }

    if (currentLine.length > 0 || lines.length === 0) {
      if (normalizedLimit > 0 && lines.length >= normalizedLimit) {
        truncated = true;
        break;
      }
      lines.push(currentLine.trimEnd());
    }

    if (
      normalizedLimit > 0 &&
      lines.length >= normalizedLimit &&
      p < paragraphs.length - 1
    ) {
      truncated = true;
      break;
    }
  }

  if (truncated && normalizedLimit > 0 && lines.length > 0) {
    const lastIdx = Math.min(lines.length, normalizedLimit) - 1;
    lines.length = lastIdx + 1;
    lines[lastIdx] = ellipsizeLine(
      lines[lastIdx],
      maxWidth,
      fontSize,
      fontWeight,
      measureWidth
    );
  }

  return lines;
}
