import type {
  PhoneActivity,
  PhoneSessionReport,
  PhoneUsageReport,
} from '../../src/shared/phone-report';

export { isPhoneReport } from '../../src/shared/phone-report';
export type {
  PhoneActivity,
  PhoneDelivery,
  PhoneQuery,
  PhoneQueue,
  PhoneSessionReport,
  PhoneUsage,
  PhoneUsageReport,
} from '../../src/shared/phone-report';

export type PhoneReport = PhoneSessionReport | PhoneUsageReport;
export type PhoneReceipt = NonNullable<PhoneActivity['delivery']>;
