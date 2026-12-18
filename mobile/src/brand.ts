import { productFor } from '../../src/shared/product';
import { config } from './config.generated';

export function mobileProduct() {
  return productFor(config.channel);
}
