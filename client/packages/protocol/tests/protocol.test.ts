import { describe, expect, it } from 'vitest';
import type { ClientCommand, CoreEvent, SceneOp, ViewStyle } from '../src/types.js';

describe('JSON protocol & SceneOp contracts', () => {
  it('round-trips CoreEvent and ClientCommand JSON payloads cleanly', () => {
    const welcome: CoreEvent = {
      type: 'WELCOME',
      protocolVersion: 1,
      player: {
        serverTimeMs: 1700000000000,
        lastAckTxId: 4,
        mode: 'live',
        channelId: 'ch_101',
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 1700000000000,
        bufferedAheadMs: 4500,
        window: {
          minSeekMs: 1699900000000,
          maxSeekMs: 1700000000000,
          seekable: true,
        },
        sourceApp: 'sweettv',
        abrCap: '1080p',
      },
      channels: [
        {
          id: 'ch_101',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_101.webp',
          archiveHours: 168,
        },
      ],
    };

    const cmd: ClientCommand = {
      type: 'SEEK_TO',
      txId: 5,
      targetMs: 1699990000000,
    };

    const parsedEvent = JSON.parse(JSON.stringify(welcome)) as CoreEvent;
    const parsedCmd = JSON.parse(JSON.stringify(cmd)) as ClientCommand;
    expect(parsedEvent).toEqual(welcome);
    expect(parsedCmd).toEqual(cmd);
  });

  it('supports ViewStyle and SceneOp tuples', () => {
    const style: ViewStyle = {
      display: 'flex',
      width: '100%',
      backgroundColor: 0x0e1117ff,
      scale: 1.05,
      transitionMs: 140,
    };
    const op: SceneOp = [1, 42, style];
    expect(op[0]).toBe(1);
    expect(op[1]).toBe(42);
  });

  it('round-trips LOAD_VOD_DETAIL, VOD_DETAIL, SEND_TEXT, TEXT_INPUT, and EPG routing fields', () => {
    const loadDetail: ClientCommand = {
      type: 'LOAD_VOD_DETAIL',
      txId: 101,
      appId: 'sweettv',
      itemId: '503',
    };
    const sendText: ClientCommand = {
      type: 'SEND_TEXT',
      txId: 102,
      text: 'МастерШеф',
      submit: true,
    };
    const vodDetail: CoreEvent = {
      type: 'VOD_DETAIL',
      txId: 101,
      appId: 'sweettv',
      item: {
        id: 'epg_503',
        kind: 'show_tv',
        title: 'МастерШеф',
        posterUri: 'cache://poster/epg_503',
        channelId: 'ch_stb',
        startMs: 1700000000000,
      },
    };
    const textInput: CoreEvent = {
      type: 'TEXT_INPUT',
      txId: 102,
      text: 'МастерШеф',
      submit: true,
    };

    expect(JSON.parse(JSON.stringify(loadDetail))).toEqual(loadDetail);
    expect(JSON.parse(JSON.stringify(sendText))).toEqual(sendText);
    expect(JSON.parse(JSON.stringify(vodDetail))).toEqual(vodDetail);
    expect(JSON.parse(JSON.stringify(textInput))).toEqual(textInput);
  });
});
