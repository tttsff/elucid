variable "bucket_name" {
  type = string
}

module "storage" {
  source = "./modules/storage"
  bucket = var.bucket_name
}

resource "aws_s3_bucket" "orders" {
  bucket = var.bucket_name
}
