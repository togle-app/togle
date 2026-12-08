import { readPlan } from '../src/account';

const mockRpc = jest.fn();
const mockGetSession = jest.fn();
const mockHeader = jest.fn();
jest.mock('react-native-url-polyfill/auto', () => ({}));
jest.mock('@supabase/supabase-js', () => ({
  createClient: () => ({
    rpc: (name: string) => ({ setHeader: (header: string, value: string) => {
      mockHeader(header, value);
      return mockRpc(name);
    } }),
    auth: { getSession: () => mockGetSession() },
  }),
}));
jest.mock('react-native-keychain', () => ({}));
jest.mock('../src/config.generated', () => ({
  config: { accountUrl: 'https://example.test', publishableKey: 'test' },
}));

const session = (id: string) => ({ data: { session: { user: { id }, access_token: 'test-' + id } } });
beforeEach(() => {
  jest.clearAllMocks();
  mockGetSession.mockResolvedValue(session('first'));
});

test('Studio beta access, paid or lifetime Pro, and a trial show the right mobile plan', async () => {
  const expired = new Date(Date.now() - 86_400_000).toISOString();
  const active = new Date(Date.now() + 86_400_000).toISOString();
  for (const [proEnds, trialEnds, expected] of [
    [null, null, 'free'],
    [expired, expired, 'free'],
    [expired, active, 'trial'],
    [active, active, 'pro'],
    ['infinity', expired, 'pro'],
  ]) {
    mockRpc.mockResolvedValueOnce({
      data: [{ plan: 'pro', public_beta: true, pro_ends: proEnds, trial_ends: trialEnds }],
    });
    await expect(readPlan('first')).resolves.toBe(expected);
  }
  mockRpc.mockResolvedValueOnce({ data: [{ plan: 'pro', public_beta: false }] });
  await expect(readPlan('first')).resolves.toBe('pro');
});

test('device beta access comes from the account independently of Studio beta', async () => {
  mockRpc.mockResolvedValueOnce({ data: [{ plan: 'pro', public_beta: true, reach_beta: true }] });
  await expect(readPlan('first')).resolves.toBe('beta');
  mockRpc.mockResolvedValueOnce({ data: [{ plan: 'free', public_beta: false, reach_beta: true }] });
  await expect(readPlan('first')).resolves.toBe('beta');
  mockRpc.mockResolvedValueOnce({ data: [{ plan: 'pro', public_beta: true, reach_beta: false }] });
  await expect(readPlan('first')).resolves.toBe('free');
});

test('a plan lookup cannot use the token from a different account', async () => {
  let finish!: (current: ReturnType<typeof session>) => void;
  mockGetSession.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  const plan = readPlan('first');
  finish(session('second'));
  await expect(plan).rejects.toThrow('Your account changed');
  expect(mockRpc).not.toHaveBeenCalled();
  mockRpc.mockResolvedValueOnce({ data: [{ plan: 'free' }] });
  await expect(readPlan('first')).resolves.toBe('free');
  expect(mockRpc).toHaveBeenCalledWith('my_plan');
  expect(mockHeader).toHaveBeenCalledWith('Authorization', 'Bearer test-first');
});
