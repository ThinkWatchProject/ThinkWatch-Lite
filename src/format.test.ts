import { describe, expect, it } from "vitest";
import { setLang } from "./i18n";
import type { CostBucket } from "./types";
import {
  bucketStart,
  compact,
  densify,
  latency,
  money,
  monthDay,
  ms,
  msShort,
  resetAt,
  resetIn,
  size,
  span,
  statusTone,
  tokens,
  traffic,
  when,
  whenMinute,
} from "./format";
import { usd } from "./types";

describe("延迟合成一列", () => {
  it("首字节与总耗时接近时只显示总耗时，差距大时同时显示", () => {
    expect(latency(253, 254)).toBe("254ms");
    expect(latency(492, 1486)).toBe("492→1486ms");
  });

  it("还在跑（没有总耗时）时显示已知的那个", () => {
    expect(latency(300, undefined)).toBe("300ms");
    expect(latency(undefined, undefined)).toBe("—");
  });
});

/**
 * 耗时全应用一个写法。原来流量表写「1182ms」，请求详情写「1,182ms」（注释还说和表格
 * 一样），上游页写「1,182 ms」，概览写「1.18s」—— 同一个首 token 读成了几个数。
 */
describe("耗时", () => {
  it("总耗时单独显示时取整并带毫秒单位", () => {
    expect(ms(1182.4)).toBe("1182ms");
    expect(latency(undefined, 1182)).toBe("1182ms");
  });

  it("短写法：一秒以内写毫秒，以上写秒（只给并排比量级的汇总）", () => {
    expect(msShort(0)).toBe("0ms");
    expect(msShort(438.4)).toBe("438ms");
    expect(msShort(999)).toBe("999ms");
    expect(msShort(1182)).toBe("1.18s");
    expect(msShort(12_345)).toBe("12.3s");
    expect(msShort(123_456)).toBe("123s");
  });

  /** 取整进了位的，按下一档的位数写：不是「10.00s」「100.0s」 */
  it("短写法取整之后再定位数", () => {
    expect(msShort(9_994)).toBe("9.99s");
    expect(msShort(9_996)).toBe("10.0s");
    expect(msShort(99_949)).toBe("99.9s");
    expect(msShort(99_960)).toBe("100s");
  });
});

describe("会话的跨度", () => {
  it("按秒、分、小时", () => {
    expect(span(42_400)).toBe("42 秒");
    expect(span(7 * 60_000)).toBe("7 分");
    expect(span(5_400_000)).toBe("1.5 小时");
    setLang("en");
    expect(span(42_400)).toBe("42 s");
    setLang("zh");
  });

  it("进了位就按下一档写", () => {
    expect(span(59_600)).toBe("1 分");
    expect(span(3_570_000)).toBe("1.0 小时");
  });
});

describe("绝对时间", () => {
  // 2026-09-15 14:07:09 本地时间
  const now = new Date(2026, 8, 15, 14, 7, 9).getTime();

  /** 「今天」按日历天算，不是按 24 小时 —— 隔着零点的两分钟是两天 */
  it("零点两侧分属两天", () => {
    expect(when(new Date(2026, 8, 15, 0, 1, 0).getTime(), now)).toBe("00:01:00");
    expect(when(new Date(2026, 8, 14, 23, 59, 0).getTime(), now)).toBe("09-14 23:59");
  });

  /** 会话的开始、清单的更新时刻：到分为止，日期和 `when` 一个写法（不是「9/14」） */
  it("到分为止的那一种", () => {
    expect(whenMinute(new Date(2026, 8, 15, 9, 3, 4).getTime(), now)).toBe("09:03");
    expect(whenMinute(new Date(2026, 8, 14, 23, 5).getTime(), now)).toBe("09-14 23:05");
    expect(monthDay(new Date(2026, 9, 8, 12).getTime())).toBe("10-08");
  });
});

describe("token", () => {
  it("四位数以上换 k", () => {
    expect(tokens(463, 87)).toBe("463→87");
    expect(tokens(2_345, 463)).toBe("2.3k→463");
    expect(tokens(128_000, 1_200)).toBe("128k→1.2k");
  });

  it("没有用量就不显示 0", () => {
    // 还在跑的行、以及上游没报用量的行。0 会让它在排序里冒充一个测量结果
    expect(tokens(undefined, undefined)).toBe("—");
    expect(tokens(100, undefined)).toBe("—");
  });

  /**
   * **先取整，再定单位。**按取整之前的值挑单位，9_960 写成「10.0k」、999_600 写成
   * 「1000k」—— 同一列里别的数都是「12k」「1.2M」的写法，这两个读起来像另一种量。
   */
  it("取整进了位的，按下一档写", () => {
    expect(compact(9_949)).toBe("9.9k");
    expect(compact(9_960)).toBe("10k");
    expect(compact(10_000)).toBe("10k");
    expect(compact(999_499)).toBe("999k");
    expect(compact(999_600)).toBe("1.0M");
    expect(compact(999_950)).toBe("1.0M");
    expect(compact(1_000_000)).toBe("1.0M");
  });

  it("十亿以上写 B，三位有效数字；先取整再定单位", () => {
    expect(compact(1_809_800_000)).toBe("1.81B");
    expect(compact(18_100_000_000)).toBe("18.1B");
    expect(compact(181_400_000_000)).toBe("181B");
    expect(compact(999_940_000)).toBe("999.9M");
    expect(compact(999_960_000)).toBe("1.00B");
    expect(compact(9_996_000_000)).toBe("10.0B");
  });
});

describe("一行的金额", () => {
  it("估算的带记号", () => {
    expect(money(18_000, true)).toBe("~$0.018");
    expect(money(18_000, false)).toBe("$0.018");
  });

  it("算不出来的不显示 0", () => {
    // 价目表里没有的模型 —— 不是「零元」
    expect(money(undefined, false)).toBe("—");
  });
});

it("进行中、取消和失败不能因 HTTP 状态码而被误报为成功", () => {
  expect(statusTone(undefined, "in_flight")).toBe("pending");
  expect(statusTone(200, "cancelled")).toBe("muted");
  expect(statusTone(200, "failed")).toBe("bad");
  expect(statusTone(500, "done")).toBe("bad");
  expect(statusTone(429, "done")).toBe("warn");
  expect(statusTone(200, "done")).toBe("ok");
});

it("小时、六小时和日统计按本地时间对齐", () => {
  const t = new Date(2026, 8, 15, 14, 37, 21, 500).getTime();
  for (const [hours, start] of [[1, 14], [6, 12], [24, 0]] as const) {
    expect(bucketStart(t, hours * 3_600_000)).toBe(new Date(2026, 8, 15, start).getTime());
  }
});

describe("补空桶", () => {
  const b = (at_ms: number, requests: number): CostBucket => ({
    at_ms,
    requests,
    failed: 0,
    cost_micros_exact: 0,
    cost_micros_estimated: 0,
    unpriced_requests: 0,
    no_usage_requests: 0,
    sent_bytes: 0,
    received_bytes: 0,
    input_tokens: 0,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    ttft_p50_ms: 900,
    ttft_p95_ms: 1_800,
    ttft_samples: requests,
  });

  it("补齐首尾和中间的空桶，空桶不编造延迟", () => {
    const out = densify([b(1000, 2), b(3000, 1)], 0, 5000, 1000);
    expect(out.map((x) => x.at_ms)).toEqual([0, 1000, 2000, 3000, 4000]);
    expect(out.map((x) => x.requests)).toEqual([0, 2, 0, 1, 0]);
    expect(out.map((x) => x.ttft_p50_ms)).toEqual([null, 900, null, 900, null]);
    expect(out[2]).toMatchObject({ ttft_samples: 0, sent_bytes: 0, received_bytes: 0, input_tokens: 0 });
  });

  it("一条数据都没有时给一排零，不是空数组", () => {
    expect(densify([], 0, 3000, 1000)).toHaveLength(3);
  });

  /**
   * **截掉的是最早的那一头。**图的右边写着「现在」：从起点数满上限就停的话，最近的
   * 那一段悄悄不见了。留下的格子仍然落在 `起点 + k × 格宽` 上，和 core 分的格对得上。
   */
  it("超过上限时留最近的那几格", () => {
    const out = densify([b(999_999_000, 5), b(1_000, 7)], 0, 1_000_000_000, 1000);
    expect(out).toHaveLength(500);
    expect(out.at(-1)).toMatchObject({ at_ms: 999_999_000, requests: 5 });
    expect(out[0]?.at_ms).toBe(999_500_000);
  });

  it("参数不合法时给空数组，不是抛异常", () => {
    expect(densify([], 0, 1000, 0)).toEqual([]);
    expect(densify([], 1000, 0, 1000)).toEqual([]);
  });
});

describe("金额", () => {
  it("零、非零小额和常规金额可区分", () => {
    expect(usd(0)).toBe("$0");
    expect(usd(1)).toBe("<$0.0001");
    expect(usd(50)).toBe("$0.0001");
    expect(usd(300)).toBe("$0.0003");
    expect(usd(2_500_000)).toBe("$2.50");
  });
  it("挡位按四舍五入之后的数挑", () => {
    expect(usd(9_940)).toBe("$0.0099");
    expect(usd(9_996)).toBe("$0.010");
    expect(usd(999_400)).toBe("$0.999");
    expect(usd(999_600)).toBe("$1.00");
  });
  it("负数照样写", () => {
    expect(usd(-2_500_000)).toBe("-$2.50");
  });
});

describe("额度重置时间", () => {
  it("按量级说，不精确到分", () => {
    expect(resetIn(90)).toBe("2 分钟后");
    expect(resetIn(3 * 3600)).toBe("3 小时后");
    expect(resetIn(4 * 86400)).toBe("4 天后");
  });
  /** 59 分 30 秒说成「60 分钟后」是错的量级 */
  it("进位之后换下一个量级", () => {
    expect(resetIn(3570)).toBe("1 小时后");
    expect(resetIn(86_000)).toBe("1 天后");
  });
  /** 「0 分钟后」读起来像已经重置了，而那时额度还是满的 */
  it("不足一分钟不说成零", () => {
    expect(resetIn(20)).toBe("1 分钟内");
    expect(resetIn(1)).toBe("1 分钟内");
    expect(resetIn(0.5)).toBe("1 分钟内");
  });
  /** 上游说还剩 0 秒就是刚重置了，菜单栏同一刻画的是「0m」 */
  it("正好是零才说刚刚", () => {
    expect(resetIn(0)).toBe("刚刚");
  });
  it("上游没给就是不知道，不猜", () => {
    expect(resetIn(null)).toBeNull();
    expect(resetIn(undefined)).toBeNull();
  });

  /**
   * core 给的是重置的时刻。**按现在去数**：同一个时刻，过一会儿再看要少一截 ——
   * 以前拿到的是「还有多少秒」，存下来就是一个不会走的倒计时。
   */
  it("从时刻数到现在", () => {
    const at = 1_758_000_000_000 + 3 * 3600_000;
    expect(resetAt(at, 1_758_000_000_000)).toBe("3 小时后");
    expect(resetAt(at, 1_758_000_000_000 + 2 * 3600_000)).toBe("1 小时后");
    expect(resetAt(at, at)).toBe("刚刚");
  });
  /** 时刻过去了，窗口已经重置过：手上的额度是重置之前的，不能再说「多久后」 */
  it("过去的时刻不说", () => {
    expect(resetAt(1_000, 2_000)).toBeNull();
    expect(resetAt(null, 2_000)).toBeNull();
  });

  /** 英文跟在动词后面（resets in 3 h），单位和中文一样短，天数分单复数 */
  it("英文按调用那一刻的语言说", () => {
    setLang("en");
    expect(resetIn(0)).toBe("now");
    expect(resetIn(20)).toBe("within 1 min");
    expect(resetIn(90)).toBe("in 2 min");
    expect(resetIn(3 * 3600)).toBe("in 3 h");
    expect(resetIn(86_000)).toBe("in 1 day");
    expect(resetIn(4 * 86400)).toBe("in 4 days");
    setLang("zh");
    expect(resetIn(90)).toBe("2 分钟后");
  });
});

describe("字节数", () => {
  it("按 1024 进位，不到 10 的留一位小数", () => {
    expect(size(0)).toBe("0 B");
    expect(size(1023)).toBe("1023 B");
    expect(size(1024)).toBe("1 KB");
    expect(size(3_482)).toBe("3.4 KB");
    expect(size(250_880)).toBe("245 KB");
    expect(size(1_468_006)).toBe("1.4 MB");
    // DeepSeek Harness 的会话日志单次最多 8 MiB
    expect(size(8 * 1024 * 1024)).toBe("8 MB");
    expect(size(12 * 1024 * 1024)).toBe("12 MB");
  });

  it("进位之后满 1024 KB 的写成 MB", () => {
    expect(size(1024 * 1024 - 1)).toBe("1 MB");
  });
});

describe("流量", () => {
  it("不到 100 的留一位小数，100 以上取整，整数不带 .0", () => {
    expect(traffic(0)).toBe("0 B");
    expect(traffic(1023)).toBe("1023 B");
    expect(traffic(1024)).toBe("1 KB");
    expect(traffic(12_083)).toBe("11.8 KB");
    expect(traffic(729_088)).toBe("712 KB");
    expect(traffic(65_431_142)).toBe("62.4 MB");
    expect(traffic(3 * 1024 ** 3)).toBe("3 GB");
  });

  it("进位之后满 1024 的写成下一级", () => {
    expect(traffic(1024 * 1024 - 1)).toBe("1 MB");
    expect(traffic(1024 ** 3 - 1)).toBe("1 GB");
  });
});
