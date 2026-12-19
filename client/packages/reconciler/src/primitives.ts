import { createElement, type ReactElement, type ReactNode } from 'react';
import type { TextStyle, ViewStyle } from '@tvos/protocol';

export interface ViewProps {
  style?: ViewStyle;
  children?: ReactNode;
}

export interface TextProps {
  style?: TextStyle;
  maxLines?: number;
  children?: ReactNode;
}

export interface ImageProps {
  src: string;
  resizeMode?: 'cover' | 'contain' | 'stretch';
  style?: ViewStyle;
}

export function View(props: ViewProps): ReactElement {
  return createElement('tv-view', { style: props.style }, props.children);
}

export function Text(props: TextProps): ReactElement {
  return createElement(
    'tv-text',
    { style: props.style, maxLines: props.maxLines },
    props.children
  );
}

export function Image(props: ImageProps): ReactElement {
  return createElement('tv-image', {
    src: props.src,
    resizeMode: props.resizeMode,
    style: props.style
  });
}
